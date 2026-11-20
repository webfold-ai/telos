# Intent — upgrade guide

Status: **not normative** (`docs/RFC-KEYWORDS.md` §4). Every requirement below names the check
that would enforce it, and that check does not exist yet, so each one is a note until it lands
(*The check that is owed*). A requirement that cannot fail a gate is a note, not a contract
(`docs/DIRECTION.md` #4).

## 1 · The institution

A change that breaks a reader lands with the guide that tells the reader what to do. One break,
one guide. The change that breaks a surface carries the guide; a later wave cannot repair the
omission, because the reader hit the break at the commit that shipped it.

Nothing else changes. A guide is not a changelog, not a design note and not a review: it names
one break, the population it hits, and the steps that clear it.

## 2 · Path and form

```yaml
---
description: <one sentence, the break in the reader's terms>
kind: upgrade-guide
---
```

Path: `docs/upgrade-guide/v<semver>/<kebab-item>/guide.md`. `<semver>` is the workspace
`version` in `Cargo.toml` at the commit that ships the break. `<kebab-item>` is the break in
kebab-case, one directory per break.

Outline: one `#` title, then exactly `## Change`, then exactly `## Migration`. No third `##`, no
second `## Change`. The file is at most 500 words.

| Section | Carries |
|---|---|
| `## Change` | the old behaviour, the new behaviour, and who is affected — the reader population named, not "users" |
| `## Migration` | ordered steps; each step names an exact file, key, command or symbol; the last step is `HOW TO CONFIRM:` with the command and what it prints |

The frontmatter keys are exactly `description` and `kind`, and `kind` is `upgrade-guide`. The
`description` is one sentence and names no requirement word.

Two rules govern the versions:

- **A version directory freezes at the next bump.** After the workspace version leaves `v<semver>`,
  nothing in that directory is edited. A correction lands as a new guide in the new version's
  directory.
- **A guide spans one release.** A directory never holds a guide covering two versions, and a
  backport is a new guide under the version it ships in, not an edit to the old one.

## 3 · The four breakable surfaces

A guide is owed when a change breaks one of these four, and for no other reason. Each row names
the artefact the check reads and the file a guide's steps cite.

| Surface | The break | Who is affected | The guide names |
|---|---|---|---|
| Receipt field names | a key added, renamed or dropped from the receipt schema | every reader of a receipt — dashboards, `readjudicate`, and any tool outside this repository | `docs/RECEIPTS.md`, the old and new key, the `receipt_fields` gate |
| The `intent` subcommand surface | a verb added, renamed or removed from the dispatch table, or an exit code changed | every caller that shells out to `intent` — `justfile`, scripts, MCP clients, CI jobs | `crates/intent-cli/src/main.rs`, the verb, `telos-agent/src/types.rs` for exit codes |
| SESSION_FORMAT bumps | the session event-log version moves, so an old log stops reading or a new field loses its meaning | every holder of a session log written by an earlier version | `telos-agent/src/types.rs` and the `EVENT_SCHEMA_VERSION` constant it carries |
| Control-catalog ids | a control `name` is renamed or dropped from the catalogue | every recorded run command, every closure record quoting an id, every `intent controls --control <id>` invocation | `crates/intent-cli/src/tooling/control_catalog.json`, the old and new id, the group it was in |

The session-log version is named `SESSION_FORMAT` in this document and is carried in the source
by `EVENT_SCHEMA_VERSION` (`telos-agent/src/types.rs`), whose version history starts at
v0 (W01) and v1 (W04). A guide for that surface cites the source symbol, not this document.

## 4 · The check that is owed

No check reads this document. The gate that would is named `upgrade_guides`, a new entry in the
`GATES` table of `crates/intent-cli/src/tooling/gates.rs`, with its own case in `run_controls`
beside the twenty-one existing seeded cases.

The check reads four fingerprints and the guide tree:

| Surface | Fingerprint source |
|---|---|
| receipt field names | the key set of the fenced `json` schema block in `docs/RECEIPTS.md`, the block `receipt_fields` already reads |
| the `intent` subcommand surface | the verb set of the dispatch table in `crates/intent-cli/src/main.rs` |
| SESSION_FORMAT | the value of `EVENT_SCHEMA_VERSION` in `telos-agent/src/types.rs` |
| control-catalog ids | the sorted `name` list of `crates/intent-cli/src/tooling/control_catalog.json` |

Its assertion, over the current workspace version `V`:

1. For each surface, compute `live` = the sha256 of the canonical form of that fingerprint.
2. Read `recorded`, the newest fingerprint that surface declares across `docs/upgrade-guide/`,
   newest being the highest version directory that carries one.
3. When `recorded` is absent or `recorded != live`, require a guide at
   `docs/upgrade-guide/v<V>/<kebab-item>/guide.md` that names the surface, whose frontmatter keys
   are exactly `description` and `kind` with `kind: upgrade-guide`, whose outline is one `#` then
   `## Change` then `## Migration`, whose word count is at most 500, whose `## Migration` ends in
   `HOW TO CONFIRM:`, and which records `fingerprint: <live>`.
4. Refuse when that guide is absent, or when it lives only in a frozen version directory:
   `FAIL upgrade_guides: <surface> moved (<recorded|unrecorded> -> <live>) and
   docs/upgrade-guide/v<V>/ carries no guide naming it`.

Step 2 refusing on an absent record is what stops the record being deleted to silence the check.

The control, once the check exists: edit one surface and ship no guide — set
`EVENT_SCHEMA_VERSION` to 2 in `telos-agent/src/types.rs` — and the check must red with
the line above naming `session_format` and both digests. Three further cases seed the same gate
from the other three surfaces: a receipt key renamed, a verb removed from the dispatch table, a
control id dropped from the catalogue. A guide present but malformed — three `##` sections, a
missing `HOW TO CONFIRM:`, 501 words — is the fourth refusal.

Until that check lands, the institution is unenforced and every guide in this repository is
optional.