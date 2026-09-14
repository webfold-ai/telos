# Legal-Agent Landscape: Mike OSS + Procedural-Law Mapping to Margin

> **Status:** engineering research artifact. Not legal advice.
> **Decision (2026-09-15):** zero code reuse — platform is AGPL v3, and we don't want their code regardless. Mike OSS is reference-only (concepts + workflow shapes). Everything we ship is reimplemented natively in Rust inside Margin: Cedar gates, JDM rules, loop-stage capabilities.
> **Sources:** [Mike OSS](https://github.com/Open-Legal-Products/mike) (AGPL v3, shallow-cloned at `~/projects/references/mikeoss`); [mike-workflows](https://github.com/Open-Legal-Products/mike-workflows) (`~/projects/references/mike-workflows`); [docassemble](https://github.com/jhpyle/docassemble) (MIT); AU legal references cited inline.
> **AU context:** TWN Group Pty Ltd — Australian MSP (dev entity: ptyktos). Relevant framework: LPUL/LPUCR 2015, ACL, PIPA, Limitation Acts.

---

## 1. What Mike OSS Actually Does (Procedurally)

Mike OSS is an open-source legal-AI platform (Next.js frontend + Express backend + Supabase + R2-compatible storage). It is **not** a single agent — it is a multi-agent workflow platform with a defined procedural surface.

### 1.1 Core Entities and Data Shapes

**From `backend/schema.sql`:**

| Table | Role | Key fields |
|---|---|---|
| `projects` | Matter/container | id, org_id, title, created_at |
| `documents` | Source documents | id, project_id, workflow_id, s3_key |
| `workflows` | Custom workflows | id, user_id, title, type ('assistant'\|'tabular'), prompt_md, columns_config (JSONB) |
| `mike_workflows` | Catalog workflows (immutable) | workflow_key, content_hash (sha256), version, prompt_md, columns_config, jurisdictions[], practice |
| `chats` | Conversation thread | id, project_id, user_id, model, created_at |
| `chat_messages` | Turns | id, chat_id, role, content_md, tools_caller_json |
| `tabular_reviews` | Structured document analysis | id, project_id, columns_config (JSONB), document_ids[], document_grouping ('document'\|'folder') |
| `document_edits` | Tracked changes | id, document_id, edit_plan_md, status |
| `orgs` | Tenant/firm | id, name, settings_json |
| `org_members` | Users within org | org_id, user_id, role |

### 1.2 The Real Procedural Workflow

Mike OSS supports two workflow types, each with a distinct procedural shape:

#### Type A — Assistant Workflows (SKILL.md packs)

Example: `msa-draft` (Master Services Agreement draft), `nda-review`, `corporate-approvals-review`, `cp-checklist-draft`.

**Canonical procedural steps:**

1. **Trigger:** User invokes a named workflow on a project/matter.
2. **Intake (guided conversation):** The LLM chat collects required facts via `ask_inputs` tool calls, persisting each answer to `chat_messages`. The SKILL.md defines the intake schema as a structured question sequence (e.g., MSA draft: parties, product, deal structure, commercial terms, term, support/SLA, professional services, data/AI, IP, risk allocation, other terms).
3. **Decision ledger:** The agent records unresolved or material choices as `[TBD]` with conditional options, provider-side recommendation, and tradeoffs. Nothing is silently defaulted.
4. **Complete-coverage gate:** Before any document edit, the agent produces a coverage ledger (every heading in the DOCX template marked `edit`/`retain`/`delete`/`open`).
5. **Document editing:** Uses a deterministic DOCX editor anchored on stable IDs from the working copy. Never edits the bundled template directly.
6. **Deliverable:** Attorney-review-ready output (DOCX or inline Markdown table). No sending, signing, or sharing.
7. **Audit:** Every tool call, edit, and message persisted to `chat_messages` + `document_edits`.

#### Type B — Tabular Review Workflows (structured extraction + analysis)

Example: `nda-tabular-review`, `commercial-agreement-tabular-review`, `e-discovery-tabular-review`.

**Canonical procedural steps:**

1. **Column schema:** Each workflow defines a `table-columns.yaml` with typed columns (index, name, format, prompt). Supported formats: `text`, `date`, `monetary_amount`, `percentage`, `bulleted_list`, `yes_no`, `tag`.
2. **Document grouping:** `document` (one row per document) or `folder` (one row per folder).
3. **Extraction:** LLM applies each column prompt independently to each document. Results stored in `tabular_cells`.
4. **Result:** Exportable Excel or Markdown table.
5. **Inline review chat:** A linked `tabular_review_chats` thread lets the user ask follow-up questions about extracted data.

### 1.3 Agentic Decision Points (Tools)

From `backend/src/lib/chat/tools/toolDispatcher.ts` + `toolSchemas.ts`:

- `ask_inputs` — pauses conversation to collect structured fact data; enforces completion before proceeding.
- `create_document` / `update_document` — DOCX editing via R2 storage.
- `search_courtlistener` — legal research against case law (CourtListener API).
- `list_documents`, `get_document_text` — document retrieval.
- `write_memory_file` / `read_memory_file` — scoped persistent memory per user/project.
- MCP connectors (Slack, generic MCP servers) — extend toolset.

### 1.4 Adjacent Open-Source Projects

| Project | License | Relationship to Mike OSS |
|---|---|---|
| [docassemble](https://github.com/jhpyle/docassemble) | MIT | Guided-interview document assembly (Python/YAML); strong on guided intake logic but no LLM layer; used in AU legal aid contexts |
| [LegalBench](https://github.com/HazyResearch/legalbench) (Stanford HazyResearch) | Apache 2.0 | Benchmark suite; not a workflow system; useful as evaluation data |
| [Clark](https://github.com/) | — | No public OSS release found; commercial legal AI |
| [ Harvey.ai](https://harvey.ai) / [Legora](https://legora.com) | proprietary | Commercial analogs to Mike OSS's feature set |

---

## 2. Mike OSS Procedures That Map to Margin's Loop Stages

Margin's 10-stage control loop: `OBSERVE → RECONCILE → DIAGNOSE → GENERATE → RESEARCH → SIMULATE → SELECT → AUTHORIZE → EXECUTE → VERIFY → POST → RECEIPT`

| Legal procedure | Margin loop stage(s) | Data shape in Mike | Margin analog |
|---|---|---|---|
| Conflict check | OBSERVE / AUTHORIZE | `org_members` cross-check; `projects` existing matter | `services/policy` Cedar gate — deny if counterparty_screened == false |
| Matter intake (client engagement letter) | OBSERVE / AUTHORIZE | SKILL.md intake questions → `chat_messages` | JDM `matter_intake` decision table |
| Limitation/deadline computation | DIAGNOSE / RESEARCH | `chat_messages` date extraction; SKILL.md rule logic | JDM `limitation_deadline` decision (AU: 6yr simple contract, 6yr ACL, 12yr deed, 30yr specific) |
| Document drafting (MSA, NDA review) | GENERATE / AUTHORIZE | `workflows.prompt_md` + `documents` table | JDM `docgen_approval_chain` decision |
| Tabular review / structured extraction | GENERATE | `tabular_reviews` + `tabular_cells` | Capability adapter over tabular review |
| CP checklist drafting | GENERATE | `cp-checklist-draft` SKILL.md | JDM `cp_gate` decision |
| Client engagement letter rules | AUTHORIZE | `mike_workflows` + `quick_actions` | JDM `engagement_letter` rules |
| Trust account (IOLTA) rules | AUTHORIZE / EXECUTE | Not in Mike OSS — legal practice system | JDM `trust_account` rules + Cedar `money_transfer` gate |
| Filing deadline computation | DIAGNOSE / RESEARCH | Manual calculation; no automated filing | JDM `filing_deadline` decision |
| Billing / costs disclosure | EXECUTE / POST | Not in Mike OSS | JDM `costs_disclosure` decision |

---

## 3. GoRules ZEN JDM Rule Sketches

All rules sit in `rules/jdm/` alongside `commercial-rules.json`. Version field incremented on every edit.

### 3.1 Conflict-Check Gate

```json
{
  "name": "legal-conflict-check",
  "version": "0.1.0",
  "description": "Deny opening a matter or executing legal action if a conflict is identified. AU: LPUL/LPUCR 2015 rr. 11-12. Margin: mirrors Cedar context.counterparty_screened gate.",
  "tables": {
    "conflict_types": [
      {"input": {"conflict_class": "current_client_direct", "severity": "disqualifying"}},
      {"input": {"conflict_class": "current_client_indirect", "severity": "disqualifying"}},
      {"input": {"conflict_class": "former_client_confidential", "severity": "disqualifying"}},
      {"input": {"conflict_class": "financial_interest", "severity": "review_required"}},
      {"input": {"conflict_class": "no_conflict", "severity": "clear"}}
    ]
  },
  "decisions": [
    {
      "name": "conflict_clearance",
      "kind": "table",
      "table": "conflict_types"
    },
    {
      "name": "conflict_check_passed",
      "kind": "programmatic",
      "logic": {
        "if": [
          {
            "and": [
              {"var": "input.has_conflict_check_result"},
              {"!": [{"==": [{"var": "input.conflict_class"}, "current_client_direct"]}]},
              {"!": [{"==": [{"var": "input.conflict_class"}, "current_client_indirect"]}]},
              {"!": [{"==": [{"var": "input.conflict_class"}, "former_client_confidential"]}]}
            ]
          },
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

### 3.2 Matter-Intake Schema

```json
{
  "name": "matter-intake",
  "version": "0.1.0",
  "description": "Required fields before any legal matter can proceed. Maps to Mike OSS SKILL.md intake phases. AU: LPUL s174 costs disclosure if estimated costs > $750.",
  "tables": {
    "au_jurisdiction_filing_deadlines": [
      {"input": {"claim_type": "simple_contract", "accrual_event": "breach_date", "limitation_years": 6, "suspension_events": ["disability", "Part 3 Div 2 Limitation Act"]}},
      {"input": {"claim_type": "ACL_misleading", "accrual_event": "loss_date", "limitation_years": 6, "suspension_events": ["fraud concealment"]}},
      {"input": {"claim_type": "deed", "accrual_event": "execution_date", "limitation_years": 12, "suspension_events": []}},
      {"input": {"claim_type": "specific_recovery", "accrual_event": "cause_date", "limitation_years": 30, "suspension_events": []}}
    ]
  },
  "decisions": [
    {
      "name": "intake_required_fields",
      "kind": "programmatic",
      "output_schema": {
        "client_identifier": "string (name + entity type + jurisdiction)",
        "matter_description": "string",
        "matter_type": "enum(inhouse_advice|commercial_transaction|dispute|regulatory)",
        "estimated_legal_costs_aud": "decimal_string",
        "conflict_check_completed": "boolean",
        "conflict_class": "enum(no_conflict|financial_interest|review_required|current_client_indirect|current_client_direct|former_client_confidential)",
        "jurisdiction": "enum(AU_NSW|AU_VIC|AU_QLD|AU_WA|AU_SA|AU_ACT|AU_TAS|AU_NT)",
        "engagement_letter_required": "boolean (true if costs > 750 AUD)",
        "trust_account_required": "boolean (true if client money received)"
      }
    },
    {
      "name": "intake_complete",
      "kind": "programmatic",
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
          {"and": [
            {"==": [{"var": "input.jurisdiction"}, "AU"]},
            {">=": [{"var": "input.estimated_legal_costs_aud"}, "750.00"]}
          ]},
          "required",
          "not_required"
        ]
      }
    }
  ]
}
```

### 3.3 Limitation / Deadline Computation

```json
{
  "name": "limitation-deadline",
  "version": "0.1.0",
  "description": "AU limitation periods. Sources: Limitation Act 1969 (NSW) ss 14, 19; ACL s6.6. AU: simple contract = 6yr from accrual; ACL claim = 6yr from loss; deed = 12yr; specific recovery = 30yr.",
  "decisions": [
    {
      "name": "limitation_deadline",
      "kind": "programmatic",
      "logic": {
        "if": [
          {"==": [{"var": "input.claim_type"}, "simple_contract"]},
          {
            "then": {
              "limitation_years": 6,
              "accrual_trigger": "breach_date",
              "suspension_allowed": true,
              "suspension_triggers": ["disability", "Part 3 Div 2 Limitation Act 1969"],
              "final_bar_years": 30
            }
          }
        ]
      }
    },
    {
      "name": "filing_deadline",
      "kind": "programmatic",
      "logic": {
        "if": [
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
      }
    },
    {
      "name": "deadline_status",
      "kind": "programmatic",
      "output_schema": {
        "accrual_date": "date",
        "deadline_date": "date",
        "days_remaining": "integer",
        "status": "enum(active|near|suspended|expired|near_bar)",
        "suspension_active": "boolean"
      }
    }
  ]
}
```

### 3.4 Document-Generation Approval Chain

```json
{
  "name": "docgen-approval-chain",
  "version": "0.1.0",
  "description": "Deny document generation until: intake complete + conflict cleared + coverage ledger produced + material choices confirmed. Mirrors Mike OSS msa-draft complete-coverage gate.",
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

### 3.5 Client Engagement-Letter Rules

```json
{
  "name": "engagement-letter",
  "version": "0.1.0",
  "description": "AU engagement letter requirements. LPUL s174: written disclosure required if estimated legal costs > $750 (excl GST/disbursements). LPUCR 2015 rr. 11-12: conflict check obligations.",
  "decisions": [
    {
      "name": "engagement_required",
      "kind": "programmatic",
      "output_schema": {
        "engagement_letter_required": "boolean",
        "costs_disclosure_required": "boolean",
        "conflict_check_required": "boolean",
        "trust_account_required": "boolean",
        "estimated_costs_aud": "decimal_string"
      },
      "logic": {
        "if": [
          {"and": [
            {"==": [{"var": "input.jurisdiction"}, "AU"]},
            {">=": [{"var": "input.estimated_costs_aud"}, "750.00"]}
          ]},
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

### 3.6 Trust-Account (IOLTA) Money Rules

```json
{
  "name": "trust-account",
  "version": "0.1.0",
  "description": "AU trust money rules. LPUL Part 4.2 / LPUCR 2015: general trust account (GTA) for nominal holdings; controlled money must follow written direction; trust money received without direction goes to GTA. NO trust money for non-legal services.",
  "decisions": [
    {
      "name": "trust_account_required",
      "kind": "programmatic",
      "output_schema": {
        "account_required": "enum(none|general_trust|controlled_money)",
        "basis": "string",
        "written_direction_required": "boolean",
        "permitted_investments": "array of string"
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
              "written_direction_required": false,
              "permitted_investments": ["deposits in general trust account"]
            }
          }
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
          {
            "and": [
              {"var": "input.is_trust_money"},
              {"==": [{"var": "input.money_type"}, "controlled_money"]},
              {"!": [{"var": "input.has_written_direction"}]}
            ]
          },
          {"then": {"movement_authorized": false, "gate": "written_direction", "blocking_reason": "Controlled money requires written direction before movement (LPUCR 2015)"}},
          {
            "else_if": [
              {
                "and": [
                  {"var": "input.is_trust_money"},
                  {">": [{"var": "input.amount_aud"}, "0"]}
                ]
              },
              {
                "then": {
                  "movement_authorized": true,
                  "gate": "general_trust_transfer",
                  "blocking_reason": null
                }
              }
            ]
          }
        ]
      }
    },
    {
      "name": "iolta_transfer",
      "kind": "programmatic",
      "output_schema": {
        "transfer_authorized": "boolean",
        "requires_supervisor_approval": "boolean"
      },
      "logic": {
        "if": [
          {"and": [
            {"var": "input.is_iolta"},
            {">=": [{"var": "input.holding_period_days"}, 30]}
          ]},
          {"then": {"transfer_authorized": true, "requires_supervisor_approval": true}},
          {"else": {"transfer_authorized": false, "requires_supervisor_approval": true, "blocking_reason": "IOLTA holding period not met"}}
        ]
      }
    }
  ]
}
```

---

## 4. Cedar Policy Sketches

All policies extend `policies/cedar/margin.cedar` (default-deny, identity=Agent, action=invoke). New statements are `permit` overrides for legal-capability URNs and `forbid` overrides for hard blocks.

### 4.1 Legal-Capability Entity Shape

```cedar
// Entity type asserted by the policy engine (Margin::Agent + Margin::Capability
// are constructed in services/policy/src/engine.rs)
// These capability names must match the JDM decision output keys.
entity Margin::LegalCapability = {
  name: String,          // e.g. "legal.matter.open", "legal.docgen.invoke"
  max_value_aud: String, // decimal_string; zero = no limit
  requires_human_in_loop: Boolean,
  jurisdiction: Set<String>,  // {"AU_NSW", "AU_VIC", ...}
  practice_area: String  // "commercial", "dispute", "regulatory"
}
```

### 4.2 Conflict-Check Gate Policy

```cedar
// Deny any legal matter action if conflict check is not cleared.
// Extend margin.cedar forbid block (hard override — no permit overrides forbid).
forbid (
  principal is Margin::Agent,
  action == Action::"invoke",
  resource is Margin::LegalCapability
)
when {
  // conflict_check_result must be in the context; set by services/policy
  // after running the JDM conflict_check decision.
  context.conflict_check_passed == "clear"
  ||
  // Financial interest is a soft block — requires supervisor sign-off in JDM.
  // Hard disqualifying conflicts always block.
  context.conflict_class in ["current_client_direct", "current_client_indirect", "former_client_confidential"]
};
```

### 4.3 Matter-Intake Permit

```cedar
// Permit matter-open only when: identity confirmed + intake complete + no disqualifying conflict.
permit (
  principal is Margin::Agent,
  action == Action::"invoke",
  resource is Margin::LegalCapability
)
when {
  // resource.name == "legal.matter.open"  // asserted by engine
  context.intake_complete == true &&
  context.conflict_check_passed == "clear" &&
  context.jurisdiction in resource.jurisdiction &&
  context.has_cedar_policy_version == true &&
  context.attribution_method in ["direct_reconciliation", "matched_control"]
};
```

### 4.4 Document-Generation Approval Chain

```cedar
// Document generation requires: matter open + coverage ledger + material choices confirmed.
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

// Block docgen if human-in-loop flag is set on the capability.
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

### 4.5 Trust-Account Movement Gate

```cedar
// Trust money movement — deny unless JDM trust_money_movement decision returns authorized.
// This is the IOLTA / controlled-money gate.
forbid (
  principal is Margin::Agent,
  action == Action::"invoke",
  resource is Margin::LegalCapability
)
when {
  resource.name == "legal.trust.money_movement" &&
  context.trust_money_movement_authorized == false
};

// Only allow if written direction exists (controlled money) or general trust path.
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

### 4.6 Billing / Costs Disclosure

```cedar
// Deny finalizing billing if costs disclosure has not been sent to client (AU: LPUL s174).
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

## 5. TAM / Positioning Notes: MSP Legal-Ops Automation

### 5.1 Addressable Problem

MSPs (managed service providers) running SMB/SME client books face recurring legal overhead:
- MSA drafting for each new client (standard terms, DPA, SLA)
- NDA execution with vendors and clients
- Regulatory compliance (AU: ACL, PIPA, privacy)
- Dispute/deadline tracking across multiple matter types
- Trust-account-level financial controls for client money (limited scope for MSPs but relevant for client fund handling)

### 5.2 Mike OSS as the Process Reference

Mike OSS demonstrates the correct abstraction: **structured workflow packs (SKILL.md) with typed intake schemas, coverage gates, and document generation** — not raw LLM chat. The `mike-workflows` repo (MIT-licensed) is a directly usable library of procedural legal work products.

### 5.3 Margin's Role

Margin is the **autonomous P&L agent** that wraps legal operations with economic control:

- **Cedar** enforces identity + authority gates (who can invoke legal capabilities)
- **GoRules ZEN JDM** encodes the procedural decision logic (conflict check, intake completeness, coverage ledger, limitation computation, trust-account movement, costs disclosure)
- **P&L engine** (rust_decimal) enforces solvency before legal spend is authorized
- **Decision receipts** provide the audit trail legal operations require

### 5.4 Build Sequence Recommendation

1. `legal-conflict-check` JDM + Cedar deny — first; hard gate
2. `matter-intake` JDM — second; all downstream steps require this
3. `limitation-deadline` JDM — DIAGNOSE stage; passive computation, no cost
4. `docgen-approval-chain` JDM — GENERATE stage; surfaces coverage ledger requirement
5. `engagement-letter` JDM + `costs-disclosure` — AUTHORIZE stage
6. `trust-account` JDM + Cedar `money_movement` gate — EXECUTE stage; money-critical
7. `billing` JDM + Cedar `billing.finalize` gate — POST stage

### 5.5 AU-Specific Considerations for TWN

| Concern | Framework | Mitigation |
|---|---|---|
| Conflict of interest | LPUL/LPUCR 2015 rr. 11-12 | JDM `conflict-check` + mandatory supervisor review for `review_required` |
| Costs disclosure > $750 | LPUL s174 | JDM `costs_disclosure_required` gate before billing |
| Trust money handling | LPUL Part 4.2 | JDM `trust_account_required`; controlled-money written-direction rule |
| ACL misleading conduct | ACL s18 | Cedar forbid on outbound claims; no autonomous pricing claims to end clients |
| Limitation periods | Limitation Act 1969 (NSW); similar in each state | JDM `limitation_deadline` decision; `days_remaining` field in receipts |

---

## 6. References

- Mike OSS repo: https://github.com/Open-Legal-Products/mike (AGPL v3)
- Mike workflows repo: https://github.com/Open-Legal-Products/mike-workflows (MIT)
- Docassemble: https://github.com/jhpyle/docassemble (MIT)
- AU Limitation periods: https://sprintlaw.com.au/articles/limitation-periods-for-breach-of-contract-in-australia/
- AU Costs disclosure: https://lsbc.vic.gov.au/lawyers/legal-costs/costs-disclosure (LPUL s174)
- AU Conflict rules: https://legislation.nsw.gov.au/view/whole/html/inforce/current/sl-2015-0244 (LPUCR 2015 rr. 11-12)
- AU Trust money: https://www.lawsociety.com.au/sites/default/files/2020-01/FREQUENTLY%20ASKED%20QUESTIONS%20-%20JANUARY%202020.pdf
- Margin decision receipt schema: `packages/schemas/decision-receipt.schema.json`
- Margin Cedar policy: `policies/cedar/margin.cedar`
- Margin GoRules ZEN rules: `rules/jdm/commercial-rules.json`
- Legal risk model: `docs/compliance/legal-risk-model.md`
