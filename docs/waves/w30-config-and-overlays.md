# W30 — Config core and the summoned overlays (Log, Settings)

Status: ready for dispatch once W01 and W29 close (W01 holds `intent-cli`; W29 holds the design
surface and its control pins). Authority: `docs/DIRECTION.md` owner decisions (concept E; general
Log + Settings), `docs/study/config-ux.md` (friction evidence), `design/settings-design.md` (the
approach). Normative language: RFC 2119/8174 (`docs/RFC-KEYWORDS.md`).

## 1. Goal

One typed, layered, provenance-carrying config; one pure edit core shared by CLI, TUI and the
file; and two summoned overlays — a general **Log** and a **Settings** menu — on the calm surface.

## 2. Tasks

- **T1 — Strict layered loader.** Layers: built-in defaults (versioned) → user
  `~/.config/intent/config.toml` → project `.intent/config.toml` → local
  `.intent/config.local.toml` → `--set`. Typed TOML with `deny_unknown_fields`; unknown key =
  hard error with an edit-distance suggestion; deterministic merge (scalars replace, maps merge,
  lists replace unless `+=`, `null` resets); comments preserved (`toml_edit`); **the existing
  `intent-core/src/config.rs` silent-ignore behaviour is finding #2 in the study and MUST be
  fixed here.**
- **T2 — `intent config` CLI.** `show --provenance` (each effective value prints layer/file/line
  and shadowed values), `get`/`set`/`edit`/`validate`, `schema` (machine-readable), and
  `import opencode|claude-code|codex --dry-run` with a stable per-key diff and explicit
  `ignored` / `needs-secret-reference` verdicts. The CLI and the overlay MUST call the same core.
- **T3 — Change events and receipts.** A settings change emits `config_change`
  (key, old→new, layer, actor, receipt); boundary keys (policy, approvals, sandbox, providers)
  also produce a receipt. Secrets never appear in any event, log or overlay (always `••••`).
- **T4 — Pure core.** `merge_effective` / `ConfigEdit` are pure functions over typed settings;
  register them in `docs/PROOF.md` (Aeneas candidate where integer/fixed-point encodable, else
  `Named trust` with the reason) **before** merge.
- **T5 — Overlays.** Build the Log and Settings overlays per `design/f-log.html` and
  `design/f-settings.html`: searchable single list, no tabs/tables, in-place validated edit,
  expandable provenance, undo. Summoned only (no persistent rail).

## 3. Controls

- Unknown key ⇒ exit ≠ 0 with a suggestion (mutation: remove `deny_unknown_fields` ⇒ red).
- `config show --provenance` is byte-deterministic across runs and rebuilds.
- A TUI edit, the CLI edit, and the resulting file bytes agree (round-trip test).
- A secret can never be echoed: seed a literal secret in a test config ⇒ hard error; a
  resolver-backed secret renders `••••` in `show`, logs, events and the overlay.
- Import dry-run diff is stable and re-running it changes nothing.
- Merge-rule property tests (scalars/maps/lists/`null`) plus a shadowed-value fixture.

## 4. Acceptance

All controls red-on-removal; the study's five worst problems each demonstrably impossible in the
new design (with the test that proves it); both overlays legible at 80×24 and 120×40; two
adversarial reviews from non-implementer families (or a recorded exception per the owner policy).

## 5. Proof

Pure `merge_effective`/`ConfigEdit` registered in `docs/PROOF.md` (see T4). No other proof owed.

## 6. Out of scope

Storing secret material; changing non-negotiables; new settings semantics beyond
`design/settings-design.md`; the Evolver editing config (that returns with W06+ under the
constitution).
