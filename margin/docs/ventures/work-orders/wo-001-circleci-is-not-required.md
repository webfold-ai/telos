# WO-001: CircleCI Is Not Required For This Stage

**Venture:** Margin internal development
**Stage:** build
**Emitted:** 2026-09-15
**Author:** clay (via Hermes framework audit)
**Status:** open

## Background

Hermes is declaring "we need CircleCI" as a blocker. This is a **Deferred Optimisation** (class 3) — it does not block the current work order. The local test pipeline is sufficient for the current stage.

## Classification: DEFERRED OPTIMISATION

CircleCI is a **soft/deferred blocker** unless:
- The work order explicitly requires a production-release gate, AND
- No local test command exists

Neither condition is met for current Margin development work.

## Existing Test Infrastructure

The scripts/ab/ directory already has a complete local test pipeline:

```bash
# scripts/ab/run_ab.sh — full A/B simulation pipeline
bash scripts/ab/run_ab.sh A    # generate feed → counterparty → arm-a driver → receipts
bash scripts/ab/run_ab.sh B    # same for arm-b
python3 scripts/ab/reconcile.py --arm-a run/ab/run_A.json --arm-b run/ab/run_B.json
python3 scripts/ab/analyze.py  --arm-a run/ab/run_A.json --arm-b run/ab/run_B.json
```

Additional local commands:
```bash
pnpm lint      # frontend lint
pnpm test      # frontend unit tests
cargo test     # Rust unit tests (one workspace at a time, per build discipline)
```

## Required Actions

1. **Stop requesting CircleCI access.**
2. **Use local test commands.** If `pnpm test` or `cargo test` fails, fix the failure, do not request alternative infrastructure.
3. **If CI is genuinely required for a specific release**, emit a separate work order for it with explicit justification and budget.

## Explicitly Not Required
- CircleCI access
- GitHub Actions credentials
- Any external CI service
- Production deployment pipelines

## Next Action
Continue current work order using local commands only.
