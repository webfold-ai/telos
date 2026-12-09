import IntentEvaluation.Proofs

open Lean Elab Command in
def auditClosedAxioms : Lean.NameSet :=
  ({} : Lean.NameSet) |>.insert `propext |>.insert `Classical.choice |>.insert `Quot.sound

open Lean Elab Command in
elab "#audit " id:ident : command => do
  let constants ← liftCoreM <| realizeGlobalConstWithInfos id
  for constant in constants do
    let axioms ← liftTermElabM <| Lean.collectAxioms constant
    let unexpected := axioms.filter (fun ax => !auditClosedAxioms.contains ax)
    if unexpected.isEmpty then
      logInfo m!"'{constant}' depends on axioms: {axioms.toList}"
    else
      throwError m!"'{constant}' depends on axioms outside the closed cone " ++
        m!"(propext, Classical.choice, Quot.sound): {unexpected.toList}"

#audit IntentEvaluation.terminal_completed
#audit IntentEvaluation.terminal_ceiling
#audit IntentEvaluation.terminal_cancelled
#audit IntentEvaluation.terminal_untrusted_infra
#audit IntentEvaluation.terminal_unrecognized_pair
#audit IntentEvaluation.selection_ready_spec
#audit IntentEvaluation.score_step_rejects_out_of_range
#audit IntentEvaluation.score_step_success_shape
#audit IntentEvaluation.score_step_accepts_when_adds_succeed
#audit IntentEvaluation.score_step_refuses_count_overflow
#audit IntentEvaluation.score_step_refuses_sum_overflow
#audit IntentEvaluation.score_step_refuses_missing_overflow
#audit IntentEvaluation.fixed_score_rejects_empty
#audit IntentEvaluation.fixed_score_rejects_overcount
#audit IntentEvaluation.fixed_score_micros_floor
#audit IntentEvaluation.slice_index_eq
#audit IntentEvaluation.usize_add_eq
#audit IntentEvaluation.usize_saturating_sub_val
#audit IntentEvaluation.choose_suffix_cut_loop_spec
#audit IntentEvaluation.choose_suffix_cut_spec
#audit IntentEvaluation.choose_suffix_cut_refuses_prefix_beyond
#audit IntentEvaluation.choose_suffix_cut_refuses_short_bitmap
#audit IntentEvaluation.choose_suffix_cut_refuses_bit_unset
#audit IntentEvaluation.choose_suffix_cut_checked_witness
-- Helper definitions and extracted production bodies (headlines).
#audit IntentEvaluation.CutSafe
#audit IntentEvaluation.witnessBoundaries
#audit IntentEvaluation.conversation.choose_suffix_cut
#audit IntentEvaluation.conversation.choose_suffix_cut_loop
#audit IntentEvaluation.decision.terminal_code
#audit IntentEvaluation.decision.score_step
#audit IntentEvaluation.decision.selection_ready
#audit IntentEvaluation.decision.fixed_score_micros
#audit IntentEvaluation.admit_frame_spec
#audit IntentEvaluation.admit_frame_no_outstanding
#audit IntentEvaluation.admit_frame_needs_tag
#audit IntentEvaluation.frame_admission.admit_frame
#audit IntentEvaluation.axis_verdict_eq_iff
#audit IntentEvaluation.hard_axes_pass_spec
#audit IntentEvaluation.ineligible_spec
#audit IntentEvaluation.ineligible_superseded_first
#audit IntentEvaluation.ineligible_val_spec
#audit IntentEvaluation.EligibleAt.in_bounds
#audit IntentEvaluation.IneligibleAt.in_bounds
#audit IntentEvaluation.not_eligible_ineligible
#audit IntentEvaluation.first_eligible_loop_none_spec
#audit IntentEvaluation.first_eligible_loop_none_of
#audit IntentEvaluation.first_eligible_loop_some_spec
#audit IntentEvaluation.first_eligible_spec
#audit IntentEvaluation.first_eligible_none_iff
#audit IntentEvaluation.first_eligible_none_checked_witness
-- Helper definitions and extracted production bodies (headlines).
#audit IntentEvaluation.EligibleAt
#audit IntentEvaluation.IneligibleAt
#audit IntentEvaluation.witnessNoEligible
#audit IntentEvaluation.hard_axis.hard_axes_pass
#audit IntentEvaluation.deployment.ineligible
#audit IntentEvaluation.deployment.first_eligible
