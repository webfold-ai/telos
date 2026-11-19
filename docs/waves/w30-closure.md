# W30 closure — config core (T1–T4)

Status: **closed 2026-09-25** for T1–T4 (merged as `8e04577`); the TUI overlays (T5) are the
next pass. Review exception recorded (MiMo dispatched fire-and-forget; Gemini lane quota-dead).

## Merged commits

`779330c` layered settings core (defaults → user → project → local → `--set`) · `e9da101`
`intent config` CLI · `80a604e` events/receipts + PROOF rows + controls · `bc8a4d7` clippy sizing.

## Deliverables

- `telos-core/src/settings/{mod,model,merge,secret}.rs`: typed TOML with
  `deny_unknown_fields` and edit-distance suggestions; deterministic merge (scalars replace, maps
  merge key-by-key, lists replace unless `+=`, `null` unsets); per-key provenance (layer, file,
  line, shadowed values); comments preserved; the legacy silent-ignore in `config.rs` fixed.
- `crates/intent-cli/src/config_cmd.rs`: `show --provenance`, `get`/`set`/`edit`/`validate`,
  `schema`, `import opencode|claude-code|codex --dry-run` with stable diffs and
  `ignored`/`needs-secret-reference` verdicts. CLI and the future overlay share the same pure core.
- `config_change` events and boundary receipts; secrets by reference only; literal secrets refused;
  `••••` redaction in output, events and logs.
- PROOF rows for `merge_effective`/`apply_edit`/edit-distance (owed; Named trust until refined).

## Controls

Seven via `scripts/w30-controls.py` (wired into the justfile by the integrator), all
red-on-removal: unknown key, layer precedence, comment preservation, literal-secret refusal, event
redaction, import never echoing a source secret, boundary receipt.

## Decisions and deferrals (recorded)

1. **T5 overlays deferred**: the Settings/Log overlays must reuse `ConfigEdit`/`apply_edit`; the
   CLI half of “TUI ≡ CLI ≡ bytes” is proven (round-trip stability, byte comment preservation).
2. **`+=`/`null` are patch kinds** on the CLI/`--set` layer and in the pure core; file layers use
   ordinary TOML with absence = unset. In-file `+=`/reset syntax needs an explicit decision.
3. **Boundary keys**: `permissions|sandbox|providers|credentials` today (`policy|approvals`
   reserved); boundary changes emit receipts.
4. **Literal-secret detection is heuristic** (secret-named keys/tables, bare `credentials.<name>`,
   known prefixes); `deny_unknown_fields` is the backstop. Secrets-by-reference is the contract;
   the heuristic is not a proof.
5. **Environment**: the worktree was relocated to `~/.cache/wt-w30` because `/tmp` hit 0 bytes —
   reinforcing W19's serialisation/space note.

## Proof

Rows added in `docs/PROOF.md` §4; `merge_effective`/`apply_edit` are pure and registered as owed
(Named trust until the W15-era refinement pass includes them).

## Review

MiMo dispatched fire-and-forget after merge; integrator verification: 366 tests, gates green, all
seven W30 controls red-as-required.

## Fix pass (MiMo block): complete

`138229e` `edit` routes the pre/post layer diff through `commit()` (validated, evented, boundary
keys receipted; invalid/secret edits leave the file untouched; no-ops write nothing) · `61ddaf2`
session/`--set` entries strict-parsed like file layers and all text renderers redact · `684825c`
codex `model` mapping honest (`ignored` + reason instead of a lying `mapped`) · `197b881` one
`secret::is_secret_name` across importers · `afad545` event path redacts unquoted values and one
shared `secret_path` predicate · `0dafe91` no-op changes mint nothing · `286a90e`/`bb00efe` stray
`expect`/`unwrap` removed (`to_jsonl` stays total for the overlay caller) · `c748845` doc drift and
control numbering aligned to the design §13 (C1–C10; C5/C8 deferred and documented).

Ten `w30-controls.py` controls red-on-removal, including the new session-set validation, text
redaction and edit-receipt controls. Verified on merged `main`: 473 tests / 0 failed; all control
families green. MiMo recheck dispatched fire-and-forget.

Residuals: a documented `expect` remains in `settings::model::defaults()` (not in the finding's
list; built-in defaults are compiled constants); C5 migration receipts and C8 file-watch reload
stay deferred by the wave. A shared `CARGO_TARGET_DIR` across worktrees can reuse test binaries
whose embedded `CARGO_MANIFEST_DIR` points at a deleted worktree — `cargo clean -p <local crates>`
resolves it (instrument note for the gate-identity register; W19).
