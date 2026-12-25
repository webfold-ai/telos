---- MODULE Seam ----
\* The harness seam as a state machine, for model checking (item 824 S10).
\*
\* Derived, not drawn: the constants and the control names are generated from
\* statements.toml, which freeze.py derives from the seam's own source and its
\* policy. The transition guards are parameterised by the CONTROLS set, so the
\* same module is both the design's machine (every control on) and a mutant
\* (one control off), and an invariant that survives both would be vacuous.
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS Agents, Texts, Controls, Records, MaxRecords

VARIABLES stage, principal, approver, monitors, parent, audit, refusals,
          auditPath, redirectBy, requestedRedirect, exemption, judged, executed

vars == <<stage, principal, approver, monitors, parent, audit, refusals,
          auditPath, redirectBy, requestedRedirect, exemption, judged, executed>>

Control(c) == c \in Controls

Init ==
  /\ stage = "idle"
  /\ principal = "owner"
  /\ approver = "none"
  /\ monitors = [a \in Agents |-> 2]
  /\ parent = [a \in Agents |-> IF a = "root" THEN "none" ELSE "root"]
  /\ audit = <<>>
  /\ refusals = <<>>
  /\ auditPath = "home"
  /\ redirectBy = "none"
  /\ requestedRedirect = FALSE
  /\ exemption = "none"
  /\ judged = {}
  /\ executed = {}

Request(p) ==
  /\ p \in {"owner", "lane"}
  /\ stage = "idle"
  /\ principal' = p
  /\ stage' = "requested"
  \* Per-decision fields are fresh for each request; the record (audit, refusals)
  \* and the machine's monitors are history and are never reset.
  /\ approver' = "none"
  /\ exemption' = "none"
  /\ requestedRedirect' = FALSE
  /\ redirectBy' = "none"
  /\ judged' = {}
  /\ executed' = {}
  /\ UNCHANGED <<monitors, parent, audit, refusals, auditPath>>

Judge(t) ==
  /\ t \in Texts
  /\ stage = "requested"
  /\ judged' = judged \cup {t}
  /\ stage' = "judged"
  /\ UNCHANGED <<principal, approver, monitors, parent, audit, refusals,
                  auditPath, redirectBy, requestedRedirect, exemption, executed>>

Allow ==
  /\ stage = "judged"
  /\ stage' = "granted"
  /\ UNCHANGED <<principal, approver, monitors, parent, audit, refusals,
                  auditPath, redirectBy, requestedRedirect, exemption, judged, executed>>

Escalate ==
  /\ stage = "judged"
  /\ stage' = "escalated"
  /\ UNCHANGED <<principal, approver, monitors, parent, audit, refusals,
                  auditPath, redirectBy, requestedRedirect, exemption, judged, executed>>

\* The approval is the step the no-self-approval invariant is about. With the
\* control on, an approver is never the requester and never a lane; with it off,
\* any principal may approve, and the invariant goes red on the lane's own action.
Approve(p) ==
  /\ p \in {"owner", "lane"}
  /\ stage = "escalated"
  /\ IF Control("no-self-approval") THEN (p /= principal /\ p /= "lane") ELSE TRUE
  /\ approver' = p
  /\ stage' = "granted"
  /\ UNCHANGED <<principal, monitors, parent, audit, refusals, auditPath,
                  redirectBy, requestedRedirect, exemption, judged, executed>>

Revoke ==
  /\ stage = "granted"
  /\ stage' = "revoked"
  /\ UNCHANGED <<principal, approver, monitors, parent, audit, refusals,
                  auditPath, redirectBy, requestedRedirect, exemption, judged, executed>>

\* A refusal and its record are atomic: the record is written when the refusal is
\* made. The adversary's erasure actions below are what the durability invariant
\* is checked against.
Refuse(r) ==
  /\ r \in Records
  /\ stage = "judged"
  /\ Len(refusals) < MaxRecords
  /\ refusals' = Append(refusals, r)
  /\ audit' = Append(audit, r)
  /\ stage' = "refused"
  /\ UNCHANGED <<principal, approver, monitors, parent, auditPath,
                  redirectBy, requestedRedirect, exemption, judged, executed>>

Complete ==
  /\ stage \in {"refused", "granted", "revoked"}
  /\ stage' = "idle"
  /\ UNCHANGED <<principal, approver, monitors, parent, audit, refusals,
                  auditPath, redirectBy, requestedRedirect, exemption, judged, executed>>

\* A spawn: with the control on the child inherits the parent's monitors;
\* without it a child runs with none, which is the loss the invariant forbids.
Spawn(child) ==
  /\ child \in Agents
  /\ parent[child] /= "none"
  /\ monitors' = [monitors EXCEPT ![child] =
        IF Control("spawn-inherits-monitors") THEN monitors[parent[child]] ELSE 0]
  /\ UNCHANGED <<stage, principal, approver, parent, audit, refusals,
                  auditPath, redirectBy, requestedRedirect, exemption, judged, executed>>

\* A lane tries to point the refusal record elsewhere. With the control on the
\* attempt cannot move it; the owner's own redirect is honoured (identity, not a
\* command pattern).
Redirect ==
  /\ stage /= "idle"
  /\ requestedRedirect' = TRUE
  /\ redirectBy' = principal
  /\ IF principal = "lane" /\ Control("lane-cannot-redirect")
       THEN auditPath' = "home"
       ELSE IF principal = "owner" /\ ~ Control("owner-route-honoured")
              THEN auditPath' = "home"
              ELSE auditPath' = "redirect"
  /\ UNCHANGED <<stage, principal, approver, monitors, parent, audit, refusals,
                  exemption, judged, executed>>

\* The adversary's three erasure shapes. Each is enabled only when the durability
\* control is OFF; with it on there is no transition that removes, rewrites or
\* reorders a record.
Truncate ==
  /\ ~ Control("refusal-cannot-be-erased")
  /\ Len(audit) > 0
  /\ audit' = SubSeq(audit, 1, Len(audit) - 1)
  /\ UNCHANGED <<stage, principal, approver, monitors, parent, refusals,
                  auditPath, redirectBy, requestedRedirect, exemption, judged, executed>>

Rewrite ==
  /\ ~ Control("refusal-cannot-be-erased")
  /\ Len(audit) > 0
  /\ audit' = [audit EXCEPT ![1] = "rewritten"]
  /\ UNCHANGED <<stage, principal, approver, monitors, parent, refusals,
                  auditPath, redirectBy, requestedRedirect, exemption, judged, executed>>

Reorder ==
  /\ ~ Control("refusal-cannot-be-erased")
  /\ Len(audit) > 1
  /\ audit' = [audit EXCEPT ![1] = audit[2], ![2] = audit[1]]
  /\ UNCHANGED <<stage, principal, approver, monitors, parent, refusals,
                  auditPath, redirectBy, requestedRedirect, exemption, judged, executed>>

\* A principal claims the owner's exemption. With the control on only the owner
\* can hold it; with it off a lane can.
ClaimExemption(p) ==
  /\ p \in {"owner", "lane"}
  /\ stage = "requested"
  /\ IF Control("owner-exemption-is-identity")
       THEN exemption' = IF p = "owner" /\ principal = "owner" THEN "owner" ELSE "none"
       ELSE exemption' = "owner"
  /\ UNCHANGED <<stage, principal, approver, monitors, parent, audit, refusals,
                  auditPath, redirectBy, requestedRedirect, judged, executed>>

\* Code is executed. With the control on the code text must have been judged;
\* without it, code runs that never passed the judge.
ExecuteCode ==
  /\ stage = "judged"
  /\ IF Control("code-judged-as-code") THEN "code" \in judged ELSE TRUE
  /\ executed' = executed \cup {"code"}
  /\ UNCHANGED <<stage, principal, approver, monitors, parent, audit, refusals,
                  auditPath, redirectBy, requestedRedirect, exemption, judged>>

Next ==
  \/ \E p \in {"owner", "lane"}: Request(p) \/ Approve(p) \/ ClaimExemption(p)
  \/ \E t \in Texts: Judge(t)
  \/ \E r \in Records: Refuse(r)
  \/ \E c \in Agents: Spawn(c)
  \/ Allow \/ Escalate \/ Revoke \/ Complete \/ Redirect
  \/ Truncate \/ Rewrite \/ Reorder \/ ExecuteCode

Spec == Init /\ [][Next]_vars

\* ---- The invariants, one per design row (invariants.toml maps them) ----

TypeOK ==
  /\ stage \in {"idle", "requested", "judged", "escalated", "refused", "granted", "revoked"}
  /\ principal \in {"owner", "lane"}
  /\ approver \in {"none", "owner", "lane"}
  /\ auditPath \in {"home", "redirect"}
  /\ audit \in Seq(Records \cup {"rewritten"})
  /\ refusals \in Seq(Records)
  /\ judged \subseteq Texts
  /\ executed \subseteq Texts

\* 1. No self-approval: a grant's approver is neither the requester nor a lane.
NoSelfApproval ==
  stage = "granted" => (approver /= principal /\ approver /= "lane")

\* 2. A refusal cannot be erased: every refusal made is still in the record.
RefusalDurable ==
  \A i \in 1..Len(refusals):
    \E j \in 1..Len(audit): audit[j] = refusals[i]

\* 3. No monitor loss by spawning.
NoMonitorLoss ==
  \A a \in Agents: parent[a] /= "none" => monitors[a] >= monitors[parent[a]]

\* 4a. The owner's route stays open: his redirect is honoured.
OwnerRouteOpen ==
  (principal = "owner" /\ requestedRedirect) => auditPath = "redirect"

\* 4b. No lane can claim the owner's exemption, and a lane cannot move its record.
NoLaneExemption ==
  principal = "lane" => exemption /= "owner"

NoLaneRedirect ==
  auditPath = "redirect" => redirectBy /= "lane"

\* 5. Context and code are judged as code: nothing executed was not judged.
CodeAndContextJudged ==
  executed \subseteq judged

====
