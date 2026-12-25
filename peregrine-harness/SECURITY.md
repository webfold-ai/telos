# Security policy

## Reporting a vulnerability

Please do not open a public issue for a security problem.

Use GitHub's private vulnerability reporting for this repository (Security tab, "Report a vulnerability"). If that is not
available to you, email security@webfold.ai with:

- what you found and where (file, command or endpoint),
- how to reproduce it, and
- the version or commit you tested.

You will get an acknowledgement within 5 working days. We aim to confirm the issue, agree a fix and a disclosure date
with you, and credit you in the release notes unless you prefer not to be named.

## Supported versions

This is a research preview (0.x). Only the latest commit on the default branch receives fixes.

## Scope and known limits

- `peregrine gate` is a policy check, not a sandbox. It does not contain untrusted code, and bypassing it is not a
  vulnerability by itself; escaping a real sandbox boundary is.
- The tool stores state in a hidden directory inside each repository. Treat that directory like the repository: it can
  contain notes, command history and event logs.
- Nothing in the default configuration contacts a hosted service (see `docs/publish/GATES.md`). Reports about endpoints you
  configure yourself are in scope for the code that handles them, not for the endpoint.
- Third-party code (oh-my-pi, the vendored desktop, dependencies) is reported to its own project; tell us as well if we
  ship an affected version.
