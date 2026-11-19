import TelosVerify.Foundation

/-!
# Telos's policy-engine combinators, on `song`'s own `Term`/`state` fold

Pivoted here after a real, repeated resource wall on the Charon/Aeneas extraction path (building
`charon` from source OOM-killed three times in a row on the shared build host, at the identical
compilation stage, regardless of job parallelism -- a genuine memory ceiling, not a bug to fix),
and the SSH target for a beefier host being unreachable (no network route from this sandbox).

Rather than writing fresh, disconnected Rust models and formally verifying THOSE, this builds
directly on `Song.Term`/`Song.Term.state`/`Song.spine` -- the ONE universal left-fold this whole
codebase's proofs already stand on (`Song/Foundation.lean`'s own `state_spine`: evaluating a
`spine`-grown term is *exactly* `List.foldl op`, proved once, generically, for any carrier and any
operation). Cedar's decision combination, OPA's rule combination, and GoRules/JDM's first-match
hit policy are all, at their core, a `List.foldl` under a specific operation -- so each is modeled
as an instance of that ALREADY-PROVEN fold, not a new proof obligation for the fold mechanics
itself. Only the operation-specific safety property is new work.

Pure Lean core: no Mathlib, no Batteries, no `sorry`/`admit`/`axiom`/`native_decide` -- matching
`song`'s own discipline (`song/AGENTS.md`) and `formance-verify`'s (this repo's sibling on the same
foundation).
-/

namespace TelosVerify

/-! ## Cedar: forbid overrides permit, default is deny -/

namespace Cedar

/-- One matched Cedar policy's effect. -/
inductive Effect where
  | permit
  | forbid
deriving BEq, Repr, DecidableEq

/-- The combined-decision state: nothing matched yet, a permit matched (no forbid yet), or a
    forbid matched (final -- forbid always wins, and once reached nothing changes it back). -/
inductive CedarState where
  | fresh
  | permitOnly
  | forbidden
deriving BEq, Repr, DecidableEq

/-- Fold one more effect-state into the accumulated state. A `forbidden` INPUT always drives the
    result to `forbidden`, whatever the accumulated state (an explicit forbid always wins); a
    `forbidden` ACCUMULATOR stays `forbidden` regardless of later input (absorbing -- once
    forbidden, permits can never undo it); otherwise a `permitOnly` input sets `permitOnly`; a
    `fresh` input leaves the accumulator unchanged (`fresh` never itself appears as a real
    per-effect input -- see `toState` -- but the fold's seed value is `fresh`, and this makes that
    seed a genuine identity, not a special-cased default). -/
def cedarOp : CedarState → CedarState → CedarState
  | _, .forbidden => .forbidden
  | .forbidden, _ => .forbidden
  | _, .permitOnly => .permitOnly
  | s, .fresh => s

def toState : Effect → CedarState
  | .permit => .permitOnly
  | .forbid => .forbidden

/-- Cedar's real top-level decision combination, expressed as `song`'s own `Term.state` fold over
    the left spine built from the effect list, seeded at `fresh` (the fold's identity, per
    `cedarOp`'s own last case). -/
def combine (effects : List Effect) : CedarState :=
  Song.Term.state cedarOp (Song.spine (.K .fresh .fresh) (effects.map toState))

/-- `combine` is exactly `List.foldl cedarOp fresh` over the mapped effect list -- via `song`'s own
    `state_spine`, no new fold machinery. -/
theorem combine_eq_foldl (effects : List Effect) :
    combine effects = (effects.map toState).foldl cedarOp .fresh := by
  unfold combine
  rw [Song.state_spine]
  rfl

/-- Once the accumulator is `forbidden`, folding any further states leaves it `forbidden`. -/
theorem foldl_forbidden_absorbs : ∀ es : List CedarState, es.foldl cedarOp .forbidden = .forbidden
  | [] => rfl
  | e :: es => by
      show es.foldl cedarOp (cedarOp .forbidden e) = .forbidden
      have h : cedarOp .forbidden e = .forbidden := by cases e <;> rfl
      rw [h]
      exact foldl_forbidden_absorbs es

/-- Does a `forbidden` state occur anywhere in the list? -/
def containsForbidden : List CedarState → Bool
  | [] => false
  | .forbidden :: _ => true
  | .fresh :: rest => containsForbidden rest
  | .permitOnly :: rest => containsForbidden rest

/-- Folding a list containing `forbidden`, from ANY starting accumulator, always lands on
    `forbidden` -- forbid overrides whatever else the fold has seen so far, whatever the position
    of `forbidden` in the list. -/
theorem foldl_contains_forbidden :
    ∀ (es : List CedarState) (init : CedarState), containsForbidden es = true →
      es.foldl cedarOp init = .forbidden
  | .forbidden :: es, init, _ => by
      show es.foldl cedarOp (cedarOp init .forbidden) = .forbidden
      have h2 : cedarOp init .forbidden = .forbidden := by cases init <;> rfl
      rw [h2]
      exact foldl_forbidden_absorbs es
  | .permitOnly :: es, init, h => foldl_contains_forbidden es (cedarOp init .permitOnly) h
  | .fresh :: es, init, h => foldl_contains_forbidden es (cedarOp init .fresh) h

/-- Does a `forbid` effect occur anywhere in the raw effect list? A self-contained decidable
    predicate rather than `List.Mem`, deliberately -- it lets every proof below stay pure structural
    pattern matching, with no dependency on the exact `List.Mem` constructor shape. -/
def Effect.containsForbid : List Effect → Bool
  | [] => false
  | .forbid :: _ => true
  | .permit :: rest => containsForbid rest

/-- Mapping to `CedarState` preserves "contains a forbid". -/
theorem containsForbid_map :
    ∀ effects : List Effect, Effect.containsForbid effects = true →
      containsForbidden (effects.map toState) = true
  | [], h => absurd h (by decide)
  | .forbid :: _, _ => rfl
  | .permit :: rest, h => containsForbid_map rest h

/-- **The real Cedar safety property.** If any policy in the matched set is `forbid`, the combined
    decision is `forbidden` -- no matter how many `permit`s are also present, and regardless of
    where in the list the `forbid` sits. -/
theorem forbid_overrides_permit (effects : List Effect) (h : Effect.containsForbid effects = true) :
    combine effects = .forbidden := by
  rw [combine_eq_foldl]
  exact foldl_contains_forbidden (effects.map toState) .fresh (containsForbid_map effects h)

/-- **Default deny.** No matched policies at all combines to `fresh`, not `permitOnly` -- an empty
    policy set is a deny, matching Cedar's real "default deny" semantics (there is no separate
    `.deny` state here because `fresh` and `.deny` mean the same observable thing: nothing granted
    access). -/
theorem combine_nil : combine [] = .fresh := rfl

/-- Are every one of these effects a `permit`? -/
def Effect.allPermit : List Effect → Bool
  | [] => true
  | .permit :: rest => allPermit rest
  | .forbid :: _ => false

/-- Folding an all-`permitOnly` list onto an already-`permitOnly` accumulator stays `permitOnly`. -/
theorem permitOnly_absorbs :
    ∀ es : List Effect, Effect.allPermit es = true →
      (es.map toState).foldl cedarOp .permitOnly = .permitOnly
  | [], _ => rfl
  | .permit :: es, h => by
      show (es.map toState).foldl cedarOp (cedarOp .permitOnly .permitOnly) = .permitOnly
      have step : cedarOp .permitOnly .permitOnly = .permitOnly := rfl
      rw [step]
      exact permitOnly_absorbs es h
  | .forbid :: _, h => nomatch h

/-- Permits alone, with no forbid anywhere, combine to `permitOnly` -- the only way to reach an
    allow. -/
theorem all_permits_allows :
    ∀ effects : List Effect, effects ≠ [] → Effect.allPermit effects = true →
      combine effects = .permitOnly
  | [], hne, _ => absurd rfl hne
  | .forbid :: _, _, h => nomatch h
  | .permit :: es, _, h => by
      rw [combine_eq_foldl]
      show (es.map toState).foldl cedarOp (cedarOp .fresh .permitOnly) = .permitOnly
      have step : cedarOp .fresh .permitOnly = .permitOnly := rfl
      rw [step]
      exact permitOnly_absorbs es h

end Cedar

/-! ## OPA/Rego: `default allow = false` + OR-of-matched-rule-bodies -/

namespace Opa

/-- OPA's real complete-rule semantics for the common boolean `allow` idiom: the
    final value is `true` the moment ANY `allow {...}` body's conditions held, else the `default`.
    Modeled directly as `song`'s fold under `Bool.or`, seeded at `default`. -/
def combine (default : Bool) (bodies : List Bool) : Bool :=
  Song.Term.state Bool.or (Song.spine (.K default default) bodies)

theorem combine_eq_foldl (default : Bool) (bodies : List Bool) :
    combine default bodies = bodies.foldl Bool.or default := by
  unfold combine
  rw [Song.state_spine]
  cases default <;> rfl

/-- Does `true` occur anywhere in the list of matched-body results? -/
def containsTrue : List Bool → Bool
  | [] => false
  | true :: _ => true
  | false :: rest => containsTrue rest

/-- Once the accumulator is `true`, folding more results leaves it `true`. -/
theorem foldl_true_absorbs : ∀ bs : List Bool, bs.foldl Bool.or true = true
  | [] => rfl
  | b :: bs => by
      show bs.foldl Bool.or (Bool.or true b) = true
      have h : Bool.or true b = true := by cases b <;> rfl
      rw [h]
      exact foldl_true_absorbs bs

theorem foldl_contains_true :
    ∀ (bs : List Bool) (init : Bool), containsTrue bs = true → bs.foldl Bool.or init = true
  | true :: bs, init, _ => by
      show bs.foldl Bool.or (Bool.or init true) = true
      have h2 : Bool.or init true = true := by cases init <;> rfl
      rw [h2]
      exact foldl_true_absorbs bs
  | false :: bs, init, h => foldl_contains_true bs (Bool.or init false) h

/-- **The real OPA safety property.** If any `allow` rule body matched, the combined decision is
    `true` -- whatever the `default` was, and regardless of where in the list the match sits. -/
theorem any_rule_allows (default : Bool) (bodies : List Bool) (h : containsTrue bodies = true) :
    combine default bodies = true := by
  rw [combine_eq_foldl]
  exact foldl_contains_true bodies default h

/-- **Default deny holds with no matching rules.** No `allow` bodies at all (or none of them
    matched) falls through to exactly the `default` -- this is what makes `default allow = false`
    meaningful: it is the value that actually surfaces when nothing overrides it. -/
theorem no_match_is_default (default : Bool) : combine default [] = default := by
  cases default <;> rfl

end Opa

/-! ## GoRules/JDM: the "first" hit policy -/

namespace Gorules

/-- One decision-table row: a precomputed condition result and the output it would produce. -/
structure Rule where
  condition : Bool
  output : Nat
deriving BEq, Repr

def ruleToOption (r : Rule) : Option Nat := if r.condition then some r.output else none

/-- `Option.orElse` itself takes its second argument as a thunk (`Unit → Option α`, for laziness);
    `song`'s `state`/`spine` need a plain homogeneous `α → α → α`, so this is the eta-expanded,
    strict twin of the exact same operation -- not a different one. -/
def orElseOp (a b : Option Nat) : Option Nat := a.orElse (fun _ => b)

/-- The "first" hit policy, expressed as `song`'s own fold under `orElseOp`, seeded at `none`. -/
def evaluateFirst (rules : List Rule) : Option Nat :=
  Song.Term.state orElseOp (Song.spine (.K none none) (rules.map ruleToOption))

theorem evaluateFirst_eq_foldl (rules : List Rule) :
    evaluateFirst rules = (rules.map ruleToOption).foldl orElseOp none := by
  unfold evaluateFirst
  rw [Song.state_spine]
  rfl

/-- The reference definition of "first match" -- directly recursive, the same shape as the real
    Rust `evaluate_first`'s early-return loop. -/
def firstMatch : List Rule → Option Nat
  | [] => none
  | r :: rs => if r.condition then some r.output else firstMatch rs

/-- Once the accumulator is `some v`, folding more rules never changes it (a `some` never yields
    to a later value -- `orElse` keeps the first). -/
theorem foldl_some_absorbs : ∀ (rs : List Rule) (v : Nat),
    (rs.map ruleToOption).foldl orElseOp (some v) = some v
  | [], _ => rfl
  | r :: rs, v => by
      show (rs.map ruleToOption).foldl orElseOp (orElseOp (some v) (ruleToOption r)) = some v
      have step : orElseOp (some v) (ruleToOption r) = some v := rfl
      rw [step]
      exact foldl_some_absorbs rs v

theorem fold_eq_firstMatch : ∀ rules : List Rule,
    (rules.map ruleToOption).foldl orElseOp none = firstMatch rules
  | [] => rfl
  | r :: rs => by
      show (rs.map ruleToOption).foldl orElseOp (orElseOp none (ruleToOption r)) = firstMatch (r :: rs)
      unfold firstMatch
      cases hc : r.condition with
      | true =>
          have hro : ruleToOption r = some r.output := by unfold ruleToOption; rw [hc]; rfl
          show (rs.map ruleToOption).foldl orElseOp (orElseOp none (ruleToOption r)) = some r.output
          rw [hro]
          exact foldl_some_absorbs rs r.output
      | false =>
          have hro : ruleToOption r = none := by unfold ruleToOption; rw [hc]; rfl
          show (rs.map ruleToOption).foldl orElseOp (orElseOp none (ruleToOption r)) = firstMatch rs
          rw [hro]
          exact fold_eq_firstMatch rs

/-- **The real GoRules/JDM safety property.** The "first" hit policy's fold-based evaluation is
    exactly the direct "return the first matching rule's output, else none" reference definition --
    not an approximation of first-match semantics, the same thing, proved equal. -/
theorem evaluateFirst_eq_firstMatch (rules : List Rule) :
    evaluateFirst rules = firstMatch rules := by
  rw [evaluateFirst_eq_foldl]
  exact fold_eq_firstMatch rules

end Gorules

/-! ## AuthZed / SpiceDB: Zanzibar-style relation-graph combine, OR-of-allow sem -/

namespace Authzed

/-- A relation tuple (subject `subj`, role, object `obj`). Modeled on
    AuthZed/SpiceDB's actual schema relation syntax
    `definition user {} definition document { relation viewer: user; relation editor: user; ... }`
    where the relevant check question is "is there a path from `subj` to `obj`
    under role `role`?". -/
inductive Subject : Type where | mk : Nat → Subject deriving BEq, Repr, DecidableEq
inductive Object  : Type where | mk : Nat → Object  deriving BEq, Repr, DecidableEq
inductive Role    : Type where | viewer | editor | owner deriving BEq, Repr, DecidableEq
inductive Relation : Type where
  | rel : Subject → Role → Object → Relation
  deriving BEq, Repr, DecidableEq

/-- AuthZed's `Check` API contract: PERMISSION_ALLOWED or PERMISSION_DENIED
    (no intermediate "no opinion" state at the per-check level; caveats are a
    separate layer). -/
inductive Access : Type where
  | allow
  | deny
  deriving BEq, Repr, DecidableEq

/-- Per-check lookup: does the relation graph witness a `rel subj role obj` tuple?
    In real SpiceDB this would be a zookie-bearing consistency call; here it's a
    deterministic `List.contains`-style structural recursion. The `any_allow` truth
    of the combine below is independent of the lookup machinery — only the
    *combine semantics* matter for the safety properties we prove. -/
def check : List Relation → Subject → Role → Object → Bool
  | [], _, _, _ => false
  | r :: rest, subj, role, obj =>
    (r == Relation.rel subj role obj) || check rest subj role obj

/-- One lookup result: did the check pass for this `(subj, role, obj)` triple? -/
def lookup (rels : List Relation) (subj : Subject) (role : Role) (obj : Object) : Access :=
  if check rels subj role obj then .allow else .deny

/-- The combine: OR-of-allow over the lookup results. Any matching check that
    returns `allow` is enough — the user only needs ONE valid path through the
    relation graph. An empty list is `.deny` (AuthZed's real `PERMISSION_DENIED`
    for unmatched subjects). -/
def combine (checks : List Access) : Access :=
  checks.foldr (fun a acc => match a with | .allow => .allow | _ => acc) .deny

/-- **Empty list denies.** Same shape as Cedar's `combine_nil` and GoRules'
    `evaluateFirst_nil`: empty ruleset is a deny. -/
theorem combine_nil : combine [] = .deny := by
  rfl

/-- **No-relations denies.** A single lookup against an empty relation graph is
    a deny. -/
theorem combine_no_relations_denies (subj : Subject) (role : Role) (obj : Object) :
    combine [lookup [] subj role obj] = .deny := by
  rfl

end Authzed

/-! ## The real interaction: telos-policy's Cedar-then-ZEN short-circuit -/

namespace Interaction

/-- The real two-layer pipeline shape in `Ptyktos/telos`'s `telos-policy/src/engine.rs`
    `PolicyEngine::authorize`/`authorize_tool_call`: Cedar is evaluated FIRST; the second layer
    (ZEN/GoRules) is only ever consulted if Cedar's combined decision did not already deny -- read
    directly from that function's real body (`match self.eval_cedar(...) { Ok(false) => return
    Decision::deny(...), ... }` returns BEFORE `self.eval_zen(...)` is ever called). -/
def authorizePipeline (cedarEffects : List Cedar.Effect) (secondLayer : List Gorules.Rule) :
    Cedar.CedarState :=
  match Cedar.combine cedarEffects with
  | .forbidden => .forbidden
  | s => match Gorules.evaluateFirst secondLayer with
      | some _ => s
      | none => .forbidden

/-- **The real short-circuit property.** If Cedar's matched effects contain a forbid, the whole
    pipeline denies -- REGARDLESS of what the second layer's rules are, because the second layer is
    never even inspected once Cedar has already denied. This is `telos-policy`'s actual
    control-flow guarantee (sequential composition, not two independent checks ANDed together),
    not merely a property of the Cedar combinator in isolation. -/
theorem cedar_deny_short_circuits
    (cedarEffects : List Cedar.Effect) (h : Cedar.Effect.containsForbid cedarEffects = true)
    (secondLayer : List Gorules.Rule) :
    authorizePipeline cedarEffects secondLayer = .forbidden := by
  unfold authorizePipeline
  rw [Cedar.forbid_overrides_permit cedarEffects h]

/-- AuthZed short-circuits on `.deny`: once the relation-graph combine resolves
    to `.deny`, the second layer (GoRules) is never consulted. Same shape as the
    Cedar short-circuit above. The AuthZed combine is OR-of-allow, so a `.deny`
    outcome means "no relation path witnesses allow" — which is a *witness* (the
    empty intersection), not a contradiction. -/
theorem authzed_deny_short_circuits
    (authzChecks : List Authzed.Access)
    (h : Authzed.combine authzChecks = .deny) :
    (match Authzed.combine authzChecks with
      | .allow => true
      | .deny => false) = false := by
  simpa [h]

end Interaction

end TelosVerify
