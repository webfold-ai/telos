# Intent — normative language (RFC 2119 / RFC 8174)

Status: binding convention for every normative document. Where a requirement uses these
keywords, the keyword is to be interpreted as described here — and only here.

## 1. Keywords

| Keyword | Meaning | Binding |
|---|---|---|
| **MUST** | absolute requirement | violation rejects the change |
| **MUST NOT** | absolute prohibition | violation rejects the change |
| **SHOULD** | recommended default; the alternative needs a documented reason | review must weigh it |
| **SHOULD NOT** | discouraged; the alternative needs a documented reason | review must weigh it |
| **MAY** | genuinely optional | no obligation |
| **REQUIRED** / **OPTIONAL** | synonyms of MUST / MAY, used sparingly | as above |

Lowercase `must`/`should`/`may` in a normative document is prose, never a requirement.

## 2. Writing rules

1. A normative statement MUST name what it applies to and be **testable**: its gate, test, or
   wave appears in the same sentence or the line below.
2. **MUST** is for product guarantees and boundaries; if a rule cannot fail a check, it is a
   **MAY** or a note — not a MUST. (A claim that cannot fail a gate is a note, not a contract.)
3. **SHOULD** MUST name the default *and* the condition under which the alternative is allowed.
4. One statement, one keyword. Compound requirements MUST be split.
5. Keywords MUST NOT be used for emphasis or in historical discussion.
6. Every normative document MUST carry the RFC 2119/8174 reference and
   `docs/RFC-KEYWORDS.md` link; `scripts/gates.py::rfc_language` enforces it.

## 3. Examples

- `Intent MUST have exactly one loop; a second runtime MUST NOT be introduced.` (gate: review,
  structural test where possible)
- `The recipe reducer SHOULD fold in one pass; a two-pass variant is allowed only when the
  single pass exceeds the row budget, with the measurement recorded.`
- `Costs MUST be recomputable from raw tokens and a versioned rate table.` (test: W20 cost
  fixture) — if it were "costs should be roughly right", it would be a note.

## 4. Where it applies

`DIRECTION.md`, `ARCHITECTURE.md`, `ROADMAP.md`, `TRUST.md`, `RECEIPTS.md`, `AESTHETIC.md`,
`DIAGNOSTICS.md`, wave briefs, and `TRUST.md` boundary rows. Study documents and `LESSONS.md`
are evidence, not normative, and MUST NOT be cited as requirements.
