# Proposal: Legal Procedural Rules for Margin

> **For:** TWN Group Pty Ltd (margin build team)
> **Date:** 2026-09-15
> **Status:** proposal — not implemented
> **Decision (2026-09-15):** no code reuse from Mike OSS (AGPL v3). All legal-procedural logic below is implemented natively in Rust inside Margin (Cedar + JDM), clean-room from the workflow *shapes* documented in the landscape doc.
> **References:** `docs/research/legal-agent-landscape.md` (full source analysis); Cedar policy at `policies/cedar/margin.cedar`; GoRules ZEN at `rules/jdm/commercial-rules.json`

---

## 1. Overview

This proposal adds a legal-operations capability layer to Margin's existing autonomous P&L engine. The layer encodes the procedural rules of legal work — conflict checks, matter intake, limitation computation, document-generation approval chains, client engagement letters, trust-account money controls, and billing — using the same Cedar + GoRules ZEN + decision-receipt architecture already in place for commercial decisions.

**Why this matters for TWN:** TWN is an Australian MSP (dev entity: ptyktos). The MSP client book runs on standard-form MSAs, DPAs, and NDAs. Legal overhead per client onboard is non-trivial, and trust-account-level controls are relevant when client money is handled. Encoding these rules in Margin's decision engine makes them auditable, versioned, and autonomous — with human-in-loop gates where required by AU law.

**Source reference:** [Mike OSS](https://github.com/Open-Legal-Products/mike) (AGPL v3) and its [mike-workflows](https://github.com/Open-Legal-Products/mike-workflows) repo (MIT) provide the canonical open-source procedural legal workflow library. The MSA-draft and NDA-review SKILL.md packs were reverse-engineered in `legal-agent-landscape.md` and provide the structural template for how procedural gates work in practice.

---

## 2. Procedural Legal Workflows → Margin Loop Stage Mapping

| Legal workflow step | Description | Margin loop stage | Margin component | New? |
|---|---|---|---|---|
| **Conflict check** | Screen new client/matter against existing clients for conflicts of interest (AU: LPUL/LPUCR 2015 rr. 11-12) | OBSERVE → AUTHORIZE | `services/policy` (Cedar) + JDM | Yes |
| **Matter intake** | Collect: client ID, entity type, matter description, jurisdiction, estimated costs. LPUL s174 costs disclosure if > $750. | OBSERVE | JDM `matter-intake` | Yes |
| **Engagement letter** | Confirm engagement terms, costs disclosure, conflict acknowledgment. Gate: must be sent/acknowledged before work proceeds. | AUTHORIZE | JDM `engagement-letter` | Yes |
| **Limitation / deadline computation** | Compute filing deadlines from accrual date. AU: simple contract 6yr, ACL 6yr, deed 12yr, specific 30yr. | DIAGNOSE / RESEARCH | JDM `limitation-deadline` | Yes |
| **Document drafting (MSA/NDA/DPAs)** | Structured generation from template + confirmed facts. Gate: coverage ledger + material choices confirmed. | GENERATE → AUTHORIZE | JDM `docgen-approval-chain` | Yes |
| **Tabular review** | Structured extraction from source documents using typed column schemas. | GENERATE | Capability adapter over `tabular_reviews` | Yes |
| **CP checklist drafting** | Generate conditions precedent checklist from credit agreement text. | GENERATE | JDM `cp-checklist` | Yes |
| **Trust-account (IOLTA) money rules** | General trust account, controlled money written-direction, IOLTA transfer. LPUL Part 4.2. | AUTHORIZE → EXECUTE | JDM `trust-account` + Cedar gate | Yes |
| **Billing / costs disclosure** | LPUL s174: disclose if estimated costs > $750. Final billing requires disclosure sent. | POST → EXECUTE | JDM `billing` + Cedar `billing.finalize` gate | Yes |
| **Filing (deadline reminder)** | Compute days-remaining for active matters. Alert when near limitation bar. | DIAGNOSE → POST | JDM `filing-deadline` | Yes |

---

## 3. Concrete Cedar Policy Sketches

All new policies extend the existing `policies/cedar/margin.cedar`. The existing `permit (principal is Margin::Agent, action == Action::"invoke", resource is Margin::Capability)` pattern becomes `Margin::LegalCapability` with jurisdiction and practice-area attributes.

### 3.1 Legal-Capability Entity Declaration (engine-side)

```cedar
// In services/policy/src/engine.rs — entity construction for Cedar evaluation:
// Margin::LegalCapability::"legal.matter.open"
// Margin::LegalCapability::"legal.docgen.invoke"
// Margin::LegalCapability::"legal.trust.money_movement"
// Margin::LegalCapability::"legal.billing.finalize"
```

### 3.2 Conflict-Check Hard Gate

```cedar
// Hard forbid — no permit overrides a forbid.
// Disqualifying conflicts (current_client_direct/indirect, former_client_confidential)
// block all legal capability invocations.
forbid (
  principal is Margin::Agent,
  action == Action::"invoke",
  resource is Margin::LegalCapability
)
when {
  context.conflict_class in [
    "current_client_direct",
    "current_client_indirect",
    "former_client_confidential"
  ]
};
```

### 3.3 Matter-Open Permit

```cedar
// Permit matter-open only when intake is complete and no hard conflict.
permit (
  principal is Margin::Agent,
  action == Action::"invoke",
  resource is Margin::LegalCapability
)
when {
  resource.name == "legal.matter.open" &&
  context.intake_complete == true &&
  context.conflict_check_passed == "clear" &&
  context.jurisdiction in resource.jurisdiction &&
  context.has_cedar_policy_version == true
};
```

### 3.4 Document-Generation Approval Chain

```cedar
// Docgen needs: matter open + coverage ledger + material choices confirmed.
permit (
  principal is Margin::Agent,
  action == Action::"invoke",
  resource is Margin::LegalCapability
)
when {
  resource.name == "legal.docgen.invoke" &&
  context.docgen_gate_status == "ready" &&
  context.coverage_ledger_produced == true &&
  context.material_choices_confirmed == true &&
  context.has_stop_conditions == true &&
  context.has_rollback == true
};

// Human-in-loop requirement on specific document types (e.g., deeds, court filings).
forbid (
  principal is Margin::Agent,
  action == Action::"invoke",
  resource is Margin::LegalCapability
)
when {
  resource.name == "legal.docgen.invoke" &&
  resource.requires_human_in_loop == true
};
```

### 3.5 Trust-Account Movement Gate

```cedar
// Block trust money movement unless JDM returns authorized.
forbid (
  principal is Margin::Agent,
  action == Action::"invoke",
  resource is Margin::LegalCapability
)
when {
  resource.name == "legal.trust.money_movement" &&
  context.trust_money_movement_authorized == false
};

// Permit trust money movement when JDM gate is passed.
permit (
  principal is Margin::Agent,
  action == Action::"invoke",
  resource is Margin::LegalCapability
)
when {
  resource.name == "legal.trust.money_movement" &&
  context.trust_money_movement_authorized == true &&
  context.trust_money_gate in ["general_trust_transfer", "written_direction"]
};
```

### 3.6 Billing Finalization Gate

```cedar
// Deny billing finalization if LPUL s174 costs disclosure required and not sent.
forbid (
  principal is Margin::Agent,
  action == Action::"invoke",
  resource is Margin::LegalCapability
)
when {
  resource.name == "legal.billing.finalize" &&
  context.costs_disclosure_required == true &&
  context.costs_disclosure_sent == false
};
```

---

## 4. GoRules ZEN JDM Rule JSON Sketches

All rules follow the `commercial-rules.json` schema pattern. Files go in `rules/jdm/`. Version increments on every edit. The `decision-receipt.schema.json` `rule_versions.jdm_ruleset_version` field is the version of the top-level ruleset file.

### 4.1 File: `rules/jdm/legal-conflict-check.json`

```json
{
  "name": "legal-conflict-check",
  "version": "0.1.0",
  "description": "LPUL/LPUCR 2015 rr. 11-12 conflict-of-interest rules. Run before any matter-open or legal-capability invocation.",
  "tables": {
    "conflict_outcomes": [
      {"input": {"conflict_class": "no_conflict", "outcome": "clear", "requires_supervisor": false}},
      {"input": {"conflict_class": "financial_interest", "outcome": "review_required", "requires_supervisor": true}},
      {"input": {"conflict_class": "current_client_indirect", "outcome": "deny", "requires_supervisor": false}},
      {"input": {"conflict_class": "current_client_direct", "outcome": "deny", "requires_supervisor": false}},
      {"input": {"conflict_class": "former_client_confidential", "outcome": "deny", "requires_supervisor": false}}
    ]
  },
  "decisions": [
    {
      "name": "conflict_check_passed",
      "kind": "programmatic",
      "logic": {
        "if": [
          {"==": [{"var": "input.conflict_class"}, "no_conflict"]},
          "clear",
          "deny"
        ]
      }
    },
    {
      "name": "matter_open_authorized",
      "kind": "programmatic",
      "logic": {
        "if": [
          {
            "and": [
              {"==": [{"var": "input.conflict_check_passed"}, "clear"]},
              {"var": "input.cedar_authorized"},
              {"==": [{"var": "input.intake_complete"}, true]}
            ]
          },
          "authorize",
          "deny"
        ]
      }
    }
  ]
}
```

### 4.2 File: `rules/jdm/matter-intake.json`

```json
{
  "name": "matter-intake",
  "version": "0.1.0",
  "description": "AU matter intake schema. LPUL s174: costs disclosure if estimated legal costs > $750 (excl GST/disbursements). LPUL/LPUCR rr. 11-12: conflict check mandatory.",
  "decisions": [
    {
      "name": "intake_complete",
      "kind": "programmatic",
      "output_schema": {
        "client_identifier:": "string",
        "matter_description": "string",
        "matter_type": "enum(inhouse_advice|commercial_transaction|dispute|regulatory)",
        "estimated_legal_costs_aud": "decimal_string",
        "conflict_check_result": "enum(clear|review_required|deny)",
        "jurisdiction": "enum(AU_NSW|AU_VIC|AU_QLD|AU_WA|AU_SA|AU_ACT|AU_TAS|AU_NT|AU_GENERAL)",
        "engagement_letter_required": "boolean",
        "costs_disclosure_required": "boolean",
        "trust_account_required": "boolean"
      },
      "logic": {
        "if": [
          {
            "and": [
              {"var": "input.has_client_identifier"},
              {"var": "input.has_matter_description"},
              {"var": "input.has_matter_type"},
              {"var": "input.has_conflict_check_result"},
              {"!": [{"==": [{"var": "input.conflict_class"}, "current_client_direct"]}]},
              {"!": [{"==": [{"var": "input.conflict_class"}, "current_client_indirect"]}]},
              {"!": [{"==": [{"var": "input.conflict_class"}, "former_client_confidential"]}]}
            ]
          },
          "complete",
          "incomplete"
        ]
      }
    },
    {
      "name": "costs_disclosure_required",
      "kind": "programmatic",
      "logic": {
        "if": [
          {
            "and": [
              {"==": [{"var": "input.jurisdiction"}, "AU"]},
              {">=": [{"var": "input.estimated_legal_costs_aud"}, "750.00"]}
            ]
          },
          "required",
          "not_required"
        ]
      }
    }
  ]
}
```

### 4.3 File: `rules/jdm/limitation-deadline.json`

```json
{
  "name": "limitation-deadline",
  "version": "0.1.0",
  "description": "AU limitation periods. Sources: Limitation Act 1969 (NSW) ss 14, 19; ACL s6.6; similar in all states. 30yr final bar.",
  "decisions": [
    {
      "name": "limitation_period",
      "kind": "programmatic",
      "output_schema": {
        "accrual_date": "date",
        "deadline_date": "date",
        "days_remaining": "integer",
        "status": "enum(active|near|suspended|expired|near_bar)",
        "suspension_active": "boolean",
        "suspension_reason": "string|null"
      },
      "logic": {
        "if": [
          {"==": [{"var": "input.claim_type"}, "simple_contract"]},
          {
            "then": {
              "limitation_years": 6,
              "accrual_trigger": "breach_date",
              "suspension_allowed": true,
              "final_bar_years": 30
            }
          },
          {
            "else_if": [
              {"==": [{"var": "input.claim_type"}, "ACL_misleading"]},
              {
                "then": {
                  "limitation_years": 6,
                  "accrual_trigger": "date_loss_suffered",
                  "suspension_allowed": true,
                  "final_bar_years": 30
                }
              }
            ]
          },
          {
            "else_if": [
              {"==": [{"var": "input.claim_type"}, "deed"]},
              {"then": {"limitation_years": 12, "accrual_trigger": "execution_date", "suspension_allowed": false, "final_bar_years": 30}}
            ]
          }
        ]
      }
    },
    {
      "name": "filing_deadline_alert",
      "kind": "programmatic",
      "output_schema": {
        "alert_level": "enum(clear|warning|critical|expired)",
        "days_remaining": "integer"
      },
      "logic": {
        "if": [
          {"<=": [{"var": "input.days_remaining"}, 0]},
          {"then": {"alert_level": "expired", "days_remaining": 0}},
          {
            "else_if": [
              {"<=": [{"var": "input.days_remaining"}, 30]},
              {"then": {"alert_level": "critical", "days_remaining": {"var": "input.days_remaining"}}}
            ]
          },
          {
            "else_if": [
              {"<=": [{"var": "input.days_remaining"}, 90]},
              {"then": {"alert_level": "warning", "days_remaining": {"var": "input.days_remaining"}}}
            ]
          },
          {"else": {"alert_level": "clear", "days_remaining": {"var": "input.days_remaining"}}}
        ]
      }
    }
  ]
}
```

### 4.4 File: `rules/jdm/docgen-approval-chain.json`

```json
{
  "name": "docgen-approval-chain",
  "version": "0.1.0",
  "description": "Document generation approval chain. Mirrors Mike OSS msa-draft complete-coverage gate: intake complete + conflict cleared + coverage ledger + material choices confirmed. No DOCX edit proceeds without coverage ledger.",
  "decisions": [
    {
      "name": "docgen_gate",
      "kind": "programmatic",
      "output_schema": {
        "gate_status": "enum(blocked|conditional|ready)",
        "blocking_items": "array of string",
        "conditional_items": "array of string",
        "coverage_ledger_produced": "boolean",
        "material_choices_confirmed": "boolean"
      },
      "logic": {
        "if": [
          {
            "and": [
              {"==": [{"var": "input.intake_status"}, "complete"]},
              {"==": [{"var": "input.conflict_check_passed"}, "clear"]},
              {"var": "input.has_workflow_key"}
            ]
          },
          "ready",
          "blocked"
        ]
      }
    },
    {
      "name": "docgen_authorized",
      "kind": "programmatic",
      "logic": {
        "if": [
          {
            "and": [
              {"==": [{"var": "input.gate_status"}, "ready"]},
              {"var": "input.coverage_ledger_produced"},
              {"var": "input.material_choices_confirmed"}
            ]
          },
          "authorize",
          "deny"
        ]
      }
    }
  ]
}
```

### 4.5 File: `rules/jdm/engagement-letter.json`

```json
{
  "name": "engagement-letter",
  "version": "0.1.0",
  "description": "AU engagement letter and LPUL s174 costs disclosure rules. Engagement letter required before work begins in all AU matters. Costs disclosure required if estimated costs > $750.",
  "decisions": [
    {
      "name": "engagement_requirements",
      "kind": "programmatic",
      "output_schema": {
        "engagement_letter_required": "boolean",
        "costs_disclosure_required": "boolean",
        "conflict_check_required": "boolean",
        "trust_account_required": "boolean"
      },
      "logic": {
        "if": [
          {">=": [{"var": "input.estimated_costs_aud"}, "750.00"]},
          {
            "then": {
              "engagement_letter_required": true,
              "costs_disclosure_required": true,
              "conflict_check_required": true,
              "trust_account_required": false
            }
          },
          {
            "else": {
              "engagement_letter_required": true,
              "costs_disclosure_required": false,
              "conflict_check_required": true,
              "trust_account_required": false
            }
          }
        ]
      }
    },
    {
      "name": "engagement_authorized",
      "kind": "programmatic",
      "logic": {
        "if": [
          {
            "and": [
              {"var": "input.conflict_cleared"},
              {"==": [{"var": "input.engagement_letter_required"}, true]},
              {"var": "input.letter_sent_or_client_acknowledged"},
              {"var": "input.cedar_authorized"}
            ]
          },
          "authorize",
          "hold"
        ]
      }
    }
  ]
}
```

### 4.6 File: `rules/jdm/trust-account.json`

```json
{
  "name": "trust-account",
  "version": "0.1.0",
  "description": "AU trust money — LPUL Part 4.2 / LPUCR 2015. General trust account (GTA) for nominal amounts; controlled money requires written direction; IOLTA (interest on lawyers' trust account) for holdings > 30 days.",
  "decisions": [
    {
      "name": "trust_account_required",
      "kind": "programmatic",
      "output_schema": {
        "account_required": "enum(none|general_trust|controlled_money)",
        "basis": "string",
        "written_direction_required": "boolean"
      },
      "logic": {
        "if": [
          {"and": [
            {"==": [{"var": "input.jurisdiction"}, "AU"]},
            {"==": [{"var": "input.service_type"}, "legal_service"]},
            {"var": "input.receiving_client_money"}
          ]},
          {
            "then": {
              "account_required": "general_trust",
              "basis": "LPUL Part 4.2",
              "written_direction_required": false
            }
          },
          {"else": {"account_required": "none", "basis": null, "written_direction_required": false}}
        ]
      }
    },
    {
      "name": "trust_money_movement",
      "kind": "programmatic",
      "output_schema": {
        "movement_authorized": "boolean",
        "gate": "enum(hold|written_direction|general_trust_transfer|require_solicitor_signoff)",
        "blocking_reason": "string|null"
      },
      "logic": {
        "if": [
          {"and": [
            {"var": "input.is_trust_money"},
            {"==": [{"var": "input.money_type"}, "controlled_money"]},
            {"!": [{"var": "input.has_written_direction"}]}
          ]},
          {"then": {"movement_authorized": false, "gate": "written_direction", "blocking_reason": "Controlled money requires written direction before movement (LPUCR 2015)"}},
          {
            "else_if": [
              {"and": [
                {"var": "input.is_trust_money"},
                {">": [{"var": "input.amount_aud"}, "0"]}
              ]},
              {"then": {"movement_authorized": true, "gate": "general_trust_transfer", "blocking_reason": null}}
            ]
          },
          {"else": {"movement_authorized": false, "gate": "hold", "blocking_reason": "Unknown money type or amount"}}
        ]
      }
    },
    {
      "name": "iolta_transfer",
      "kind": "programmatic",
      "output_schema": {
        "transfer_authorized": "boolean",
        "requires_supervisor_approval": "boolean",
        "blocking_reason": "string|null"
      },
      "logic": {
        "if": [
          {"and": [
            {"var": "input.is_iolta"},
            {">=": [{"var": "input.holding_period_days"}, 30]}
          ]},
          {"then": {"transfer_authorized": true, "requires_supervisor_approval": true, "blocking_reason": null}},
          {"else": {"transfer_authorized": false, "requires_supervisor_approval": true, "blocking_reason": "IOLTA: holding period not yet met (30 days minimum)"}}
        ]
      }
    }
  ]
}
```

---

## 5. TAM / Positioning Notes for MSP Legal-Ops Automation

### 5.1 Why MSPs Need This

MSPs selling standard-form IT services to SMBs/SMEs repeatedly perform:
1. Client onboard → MSA signing
2. Vendor NDAs
3. Sub-processor / DPA execution (for AU privacy compliance with PIPA)
4. Scope change orders with MSA amendments
5. Breach/incident response documentation
6. Dispute tracking with limitation monitoring

These are low-complexity, high-volume legal tasks that follow deterministic procedures — ideal for automation via structured workflow SKILL.md packs + decision-rule engine.

### 5.2 Mike OSS Workflow Library as the Build Starting Point

The [mike-workflows](https://github.com/Open-Legal-Products/mike-workflows) repo (MIT license) already contains:
- `msa-draft` — MSA drafting workflow (intake + coverage ledger + conditional options)
- `nda-review` / `nda-tabular-review` — NDA review with structured table output
- `corporate-approvals-review` — transaction document approval review
- `cp-checklist-draft` — conditions precedent checklist generation
- `dpa-draft` / `dpa-review` — data processing agreement (directly relevant to AU PIPA)
- `e-discovery-tabular-review` — document discovery extraction

These are MIT-licensed, structurally complete, and directly portable as reference templates for Margin's legal SKILL packs.

### 5.3 Positioning for TWN

- **Product:** Margin as the autonomous legal operations layer for MSPs
- **Differentiation:** Economic control (P&L gates + solvency checks) + procedural rule receipts (conflict check, coverage ledger, limitation dates) — not just LLM chat
- **AU niche:** LPUL/PIPA/ACL compliance built into the rules engine, not bolted on
- **Pricing model:** Per-matter flat fee billing via trust-account integration; cost-disclosure automation as a compliance feature
- **First-mover risk:** Legal AI workflow automation for MSPs is underserved; docassemble exists but requires significant YAML coding and lacks LLM augmentation

### 5.4 Build Priority

| Priority | Rule | Rationale |
|---|---|---|
| P0 | `legal-conflict-check` | Hard gate; no legal action without it |
| P0 | `matter-intake` | All downstream steps depend on it |
| P1 | `engagement-letter` | AU LPUL s174 compliance; blocks billing |
| P1 | `docgen-approval-chain` | Core legal product workflow |
| P2 | `limitation-deadline` | Passive; high value for dispute matters |
| P2 | `trust-account` | Relevant when client money is handled |
| P3 | `billing` | Costs disclosure automation |

---

## 6. Implementation Notes

- All new JDM rule files go in `rules/jdm/legal-*.json`; `commercial-rules.json` remains unchanged.
- Each JDM rule must increment its own `version` field; the top-level ruleset version in the decision receipt tracks the active ruleset snapshot.
- Cedar policies extend `policies/cedar/margin.cedar`; no existing policy statements are modified.
- The `context` object passed to Cedar and ZEN is extended with legal-specific fields (conflict_class, intake_complete, docgen_gate_status, etc.) — these fields are added to the Cedar schema in `services/policy/src/types.rs`.
- Decision receipts for legal actions emit the same `rule_versions.jdm_ruleset_version` field already in `decision-receipt.schema.json`.
- Human-in-loop for `requires_human_in_loop` capabilities: the `planner` service (SELECT stage) treats these as unresolvable without external signal and routes to supervisor queue.

---

## 7. Open Questions

1. Does the `planner` service handle `hold` outcomes from JDM legal decisions (e.g., engagement letter not yet acknowledged) as a wait state?
2. Should trust-account rules apply to TWN's own operational money or only client money held in trust? (Scope: LPUL Part 4.2 applies to law practices; TWN as MSP may not be a law practice. Clarify with counsel.)
3. Is there an existing AU legal template library (docassemble YAML, or similar) that can be ported as Margin's first SKILL.md pack set?
4. OFAC/sanctions screening: the legal-risk-model.md flags this as P0 before mainnet. Should a `sanctions_check` field be added to the conflict-check JDM output?
