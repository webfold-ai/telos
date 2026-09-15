# Incidents Register

> Log of significant operational failures, policy breaches, and systemic issues.

| ID | Date | Title | Severity | Status |
|----|------|-------|----------|--------|
| [INC-001](./INC-001-hermes-stall-circleci-inbox.md) | 2026-09-15 | Hermes Agent Stall: CircleCI and Inbox Blockers | Medium | Resolved |

---

## Severity Scale

| Level | Definition |
|-------|-----------|
| **Critical** | Venture operation halted; P&L or capital at risk; submission deadline affected |
| **High** | Major capability missing; significant manual workaround required |
| **Medium** | Agent repeatedly stalls; process failure; workaround exists |
| **Low** | Inconvenience; degraded experience; cosmetic |

---

## Process

1. **Triage** — classify severity, assign ID, set status to `Open`
2. **Document** — create `INC-XXX-*.md` under this directory
3. **Contain** — immediate workaround applied in incident doc
4. **Resolve** — root cause fixed; status → `Resolved`
5. **Review** — verify fix at next operational run; capture lessons
