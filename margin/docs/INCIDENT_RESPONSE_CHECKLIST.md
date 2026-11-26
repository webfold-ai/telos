# Incident Response Checklist

Use this checklist for every production incident. Adapt severity thresholds to your organization's policy.

---

## Phase 1: Detection & Triage (< 15 minutes)

- [ ] **Acknowledge** the alert or escalation; post `#incident` channel notification with incident ID (format: `SEPT-<NNN>`).
- [ ] **Assign severity** (Critical / High / Medium / Low):
  - **Critical**: Revenue loss, data integrity risk, or prolonged outage affecting all users.
  - **High**: Significant degradation for a subset of users or a business process; workaround exists.
  - **Medium**: Minor degradation; limited user impact; no data loss risk.
  - **Low**: Cosmetic issue; no immediate business impact.
- [ ] **Assign incident commander** (IC) — first responder is IC by default until handed off.
- [ ] **Open incident ticket** in the tracking system; link it to the `#incident` channel thread.
- [ ] **Assess blast radius**: Which services, teams, and customers are affected?
- [ ] **Check current deployment state**: What version is running? Any recent changes?

---

## Phase 2: Containment (ongoing, parallel with investigation)

- [ ] **Determine rollback path** (canary / blue-green / version rollback). If safe, execute rollback immediately.
- [ ] **Enable maintenance mode** or **traffic gating** if further writes must be prevented.
- [ ] **Preserve evidence**: Snapshot logs, database state, and metrics before any remediation changes.
- [ ] **Notify affected downstream teams** and, if customer-facing, notify Customer Success / Support.
- [ ] **For financial data incidents**: Freeze any automated reconciliation jobs to prevent premature force-closure of disputes.

---

## Phase 3: Investigation & Root Cause

- [ ] **Gather facts** (not guesses):
  - [ ] Timeline of events (from alert time to detection to now).
  - [ ] Last known good state (version, config, data).
  - [ ] Code changes deployed since last known good.
  - [ ] Infrastructure or dependency changes.
- [ ] **Narrow the blast radius**: Is the issue isolated to one service, one tenant, one region?
- [ ] **Identify root cause(s)** — aim for the deepest reason, not just the triggering event.
  - [ ] Was there a recent code change? If yes, was it reviewed? Tested? What gap allowed it through?
  - [ ] Was there a configuration change?
  - [ ] Was there a dependency failure?
  - [ ] Was there a data-quality issue?
- [ ] **Identify contributing factors** — process, tooling, or people gaps that allowed the root cause to persist.
- [ ] **Document root cause** in the incident ticket before closing investigation phase.

---

## Phase 4: Resolution & Recovery

- [ ] **Design fix** in a staging or feature branch — no direct fixes to production.
- [ ] **Validate fix in staging** with same pre-conditions as production.
- [ ] **For financial incidents**: Design and run a correction/replay script; validate correction against source of truth before applying.
- [ ] **Apply fix** (or rollback + fix, whichever is lower risk).
- [ ] **Monitor** key metrics (error rate, latency, business KPIs) for at least 30 minutes post-fix.
- [ ] **Confirm resolution**: All affected services returning to baseline; no new alerts firing.
- [ ] **Close the incident ticket**; update status channel.

---

## Phase 5: Post-Incident Review (PIR) — within 48 hours of resolution

- [ ] **Schedule PIR meeting** (include: IC, on-call responders, affected team leads, engineering manager).
- [ ] **Prepare PIR document** covering:
  - [ ] Incident summary (what happened, when, impact).
  - [ ] Detection timeline (when detected, by whom, how long to acknowledge).
  - [ ] Resolution timeline (when contained, when root cause found, when fixed).
  - [ ] Root cause(s) and contributing factor(s).
  - [ ] Detailed timeline table.
  - [ ] List of affected customers, services, and data.
- [ ] **Assign action items** in PIR document:
  - Each action item must have: description, owner, due date.
  - Categorize: **Preventive** (stop this class of incident), **Detective** (find it faster next time), **Corrective** (fix the current gap).
- [ ] **Distribute PIR** to engineering org; file in the incident log archive.

---

## Severity-Specific Reminders

| Severity | IC Handoff | PIR Timeline | Customer Notification |
|----------|-----------|--------------|-----------------------|
| Critical | Within 1 hr | Within 24 hrs | Within 2 hrs (all affected) |
| High | Within 2 hrs | Within 48 hrs | Within 4 hrs (affected subset) |
| Medium | Within 4 hrs | Within 5 days | Optional / at discretion |
| Low | Next business day | Next sprint | Not required |

---

## Pre-Mortem Anti-Patterns to Avoid

- **Blaming individuals** — focus on system and process gaps.
- **Stopping at the trigger** — dig to the root cause (5 Whys).
- **Writing the PIR before investigation is complete** — facts over speed.
- **Leaving action items unowned** — every finding needs a named owner.
- **Rolling back without understanding** — rollback is containment, not investigation.

---

*This checklist is a living document. Update based on每一次 incident retrospectives.*
