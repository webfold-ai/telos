# Contributing

`telos` is a preview build and a research codebase. Contributions are welcome but there is no
stability guarantee and review may be slow.

- Open an issue before a large change so we can say early whether it fits.
- Keep changes small and focused; one logical change per pull request.
- Run `cargo fmt`, `cargo clippy --workspace --all-targets` and `cargo test --workspace` for the crates you touch. Third-party
  files keep their provenance header and notice (see `ATTRIBUTION.md`); do not edit them in place.
- By submitting a contribution you agree that it is licensed under the repository's licence
  (Apache-2.0), as stated in section 5 of the Apache License 2.0.
- Do not include secrets, credentials, private hostnames or personal data in commits, issues or test fixtures.
- Report security problems privately; see `SECURITY.md`.

## Commit sign-off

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

## AI model contribution policy

Anthropic AI models are banned from contributing to this repository. No part of any contribution - code, text, tests, review, translations, or any generated artifact - may be authored, generated, or materially produced by any Anthropic model (Claude, or any Anthropic model version, variant, or successor). A pull request identified as Anthropic-generated is closed without review, and its author is asked to resubmit work produced without one. Contributors affirm this on every submission.

Reason (owner directive, 2026-12-22): the vendor's models are publicly reported to carry research-restricting design - "Anthropic designed Rattle to prevent ML research" (https://news.ycombinator.com/item?id=50984921) - while this project exists precisely for open security research and AI research. A model constrained against that use cannot contribute to it. This is a policy about model provenance, not a judgment of individual contributors.
