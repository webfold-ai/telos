# PR #90: owner floors: the allow-list is read from the commit, and R-M judges only a launch or a write (item 286)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-08T20:39:49Z
- Merged: 2026-12-08T21:05:47Z
- Closed: 2026-12-08T21:05:48Z
- URL: https://github.com/webfold-ai/telos/pull/90
- Head: hubert/owner-floors-review-dispositions @ 322f37b64948a7791f31eb23642744e4039b890a
- Base: main

## Body

Carries the follow-up commit that disposes the two must-fix findings of the independent review of #89. It is one commit on top of `main` (1f5ae4e93f), cherry-picked unchanged from `437fc1761255b42943c08b2d003904ced697e2ec`.

**Ordering, explicitly:** PR #89 merged at `1f5ae4e` at 06:00:52Z BEFORE this disposition landed. This PR must merge before item 220's install step. The hook is not installed anywhere yet, so no agent is affected today, but the install must happen from a `main` that carries this commit, never from `1f5ae4e`.

## Findings and fixes

**A - the allow-list could be widened without a commit (R-P).**
The placement allow-list could be widened in place, which switched off the R-P write floor. The allow-list is now read from the COMMITTED version only and may only lose lines (fail closed). Measured: in-place insert, Write naming a new entry, edit, append, truncate, tee heredoc and cp are all REFUSED; an untracked allow-list or no repository is REFUSED; deleting lines and rewriting the committed content are ALLOWED. Mutation R-P: 21 turns, 4 rows red.

**B - R-M refused ordinary reads (R-M).**
R-M now judges only a launch or a write carrying a model operand. Measured: 23 ordinary reads ALLOWED (sed print, grep, awk, git log -S, a commit message quoting a model, echo, cat, jq, tail, head, `pct exec cat`, `ssh grep`, rg, git show, `cat pools.toml`, ...), and 7 launches with `--model` / `-m` REFUSED (my-tool, aider, goose, droid, antigravity, codebuddy, claude-agent-teams). Mutation R-M: 19 turns, 7 rows red.

**C - fixed:** the named write-floor evasions - a piped producer (tee), a `dd if=` input operand, and a bare bridge in a substitution replacement - are covered with rows and a docs note.

**D - documented:** the `-m` launcher list is in `docs/OWNER-FLOORS.md`.

## Gates (measured at this head)

- `cargo test -p telos-harness -p telos-hook`: **229 passed / 0 failed** (222 at the merged head).
- Gate tables through the real gate binary, the pi seam and the in-process check: `r_p` **345** rows (246 refused / 99 allowed), `r_m` **231** (146 / 85), `r_m_exhausted` **68** (46 / 22).
- Mutation runner: **40 of 40 red**.
- Clippy `--all-targets --keep-going`: identical to `main` (22 warnings / 2 errors in untouched files).

Operately: owner-floors-in-telos-r-p-EgImKXN5Oa1jUlgdyQUh3h

## Reviews (0)

## Review comments (0)

## Issue comments (0)
