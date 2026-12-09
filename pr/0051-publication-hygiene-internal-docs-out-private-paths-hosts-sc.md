# PR #51: Publication hygiene: internal docs out, private paths/hosts scrubbed, provenance table, gates green

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-29T12:38:42Z
- Merged: 2026-11-29T13:22:33Z
- Closed: 2026-11-29T13:22:33Z
- URL: https://github.com/webfold-ai/telos/pull/51
- Head: publish/telos-hygiene @ 0341f145baabeeb8c43f99547283a6b1c09c0a31
- Base: main

## Body

Publication hygiene for telos, on top of #49 and #50 (both merged). Clears everything the `publish-gate` hygiene check finds, except what is listed with a reason.

## Done
- Removed internal planning, audit and competitor documents (`docs/study`, `docs/waves`, `docs/reviews`, SWOT/audit/ecosystem docs, `docs/ISSUES|LESSONS|ESTATE-DOCUMENTS`), all of `margin/docs`, the margin runbook, vendored legacy bench logs and recorded third-party model-output results. Kept `docs/DIRECTION.md`, `docs/ROADMAP.md` and `MIGRATION.md` because code (the `intent` static-gate's normative-docs list and its user-facing messages) reads or names them; they are scrubbed.
- Scrubbed home paths (`/home/user`), internal hostnames, the retired org and database names: dependency URLs everywhere, prose/comments/descriptions only in code. Wire formats, Cedar-matched tool names and schema ids were **not** renamed (it changes behaviour); each is in `.publish-gate/hygiene.allow` with its reason.
- `ATTRIBUTION.md`: the audit addendum (with its "not legal advice / counsel / UNVERIFIED" text) is replaced by a plain provenance table. README build note no longer hedges.
- Test-only: a non-loopback example address in `telos-gate-core` is now a documentation address.

## Evidence (build box)
- `publish-gate`: hygiene **0** findings (47 allow-listed, each with a reason), hosts 0, secrets 0 (16 allow-listed fixtures).
- Tests: `telos-gate-core` 30 passed; `telos-policy` 28+10+1+1+5+2+2 passed; `telos-agent` providers 60 passed; 0 failed.

## Not done
- Telos still cannot be built by an outsider until `iotadb` and `modelfold` are public (item 59 owns publishing them).
- `margin/` and `headroom/` remain in the tree (separate products); `margin/Cargo.lock` still names an internal source and its crate names are untouched.
- AGPL **history** purge (separate reviewed plan).

🤖 Generated with [Claude Code](https://claude.com/claude-code)

## Reviews (0)

## Review comments (0)

## Issue comments (0)
