# Lane waiting policy — the do-while-waiting pattern (R-W)

Normative for every lane this harness coordinates. The keywords MUST, MUST NOT,
SHOULD and MAY carry their [RFC 2119/8174](../../docs/RFC-KEYWORDS.md) meaning.

This file is the policy behind owner-floor rule **R-W** (advisory; the rule
text lives in the `RULES` table in `telos-harness/src/owner_floor.rs`, and this
file is what that text names). R-B ("no idle") is the system's duty: a worker
idle on an open task is woken, or its stall is named, in the same cycle. R-W is
the lane's own duty between the block and the wake: **a wait is worked, not sat
out**. (Orca item 498.)

## The rule

A lane that blocks on a resource — a box compile, a quota window, a review, a
seat — MUST **name the block** (what is pending, where its result lands, what
the wake will be), and then MUST do exactly one of:

1. **Continue** with the next step of its own deliverable that does not need
   the blocked resource, and name that step where its coordinator reads it; or
2. **Release** its seat explicitly, with a wake that re-seats it: the blocked
   state and the wake path are recorded before the seat is given up.

A lane MUST NOT sit silent — idle with no named block, no pick-up note and no
wake — while the resource it waits on resolves.

## The floors it respects

The rule composes with the floors that already exist; it overrides none of
them:

1. **Re-seat, not hoard.** A seat a lane releases is re-seated by the queue
   instrument (the coordinator's dispatch queue and stall sweep; the released
   capacity serves the queued work — Orca item 496). A lane MUST NOT hold a
   seat empty against the queue: it either works while it waits or hands the
   seat back with the wake recorded.
2. **One box compile per lane.** A lane MUST NOT start a second box compile to
   fill a wait. The wait is filled with non-box work, or it is ended by
   releasing the seat; the pending compile resumes from its pick-up note when
   it returns.
3. **One writer per item.** A lane MUST NOT touch another item's writer — not
   its worktree, its branch or its files — to fill a wait. The wait is filled
   inside the lane's own deliverable, or the seat is released.

## The pick-up note

Before a long wait begins (a build pushed, a quota window entered, a review
requested), the lane MUST write a pick-up note in its own worktree under
`.item-<n>/` (never committed): the exact command that is pending, the output
file its result lands in, and the wake (what event returns the lane to it).
The note is what makes the wait resumable — by the lane's own next turn, by
its coordinator, or by the sweep.

## The receipt class

A lane that did non-blocked work during a wait MUST name it in its final
report: **what it did while X was pending**, with the evidence each claim
needs. A wait with work in it is not idle time; the receipt is what turns the
pattern from a slogan into something the snapshot can count.

## The measurement

The floor is **zero silent-dormant lanes**. A lane is silent-dormant when it
has been idle more than 60 minutes with activity `waiting` and no pick-up
note; every blocked lane either continues (its non-blocked work is named) or
releases (its seat is back with the queue and its wake is recorded). The
snapshot — per live lane: worker-read activity, age, and pick-up notes — is
recorded with each run, with its method, so the caretaker can repeat it
exactly (Orca item 498 carries the method and the recorded snapshot).
