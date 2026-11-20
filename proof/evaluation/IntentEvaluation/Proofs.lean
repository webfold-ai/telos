import IntentEvaluation.Extract
import Mathlib

open Aeneas Aeneas.Std Result

namespace IntentEvaluation

theorem terminal_completed (verified torn : Bool) (finishCount : Std.U64)
    (closed : Bool) (finish outcome : Std.U8)
    (hv : verified = true) (ht : torn = false)
    (hc : finishCount = 1#u64) (hclosed : closed = true)
    (hf : finish = 0#u8) (ho : outcome = 0#u8) :
    decision.terminal_code verified torn finishCount closed finish outcome = ok 0#u8 := by
  simp [decision.terminal_code, hv, ht, hc, hclosed, hf, ho]

theorem terminal_ceiling (verified torn : Bool) (finishCount : Std.U64)
    (closed : Bool) (finish outcome : Std.U8)
    (hv : verified = true) (ht : torn = false)
    (hc : finishCount = 1#u64) (hclosed : closed = true)
    (hf : finish = 1#u8) (ho : outcome = 2#u8) :
    decision.terminal_code verified torn finishCount closed finish outcome = ok 1#u8 := by
  simp [decision.terminal_code, hv, ht, hc, hclosed, hf, ho]

theorem terminal_cancelled (verified torn : Bool) (finishCount : Std.U64)
    (closed : Bool) (finish outcome : Std.U8)
    (hv : verified = true) (ht : torn = false)
    (hc : finishCount = 1#u64) (hclosed : closed = true)
    (hf : finish = 2#u8) (ho : outcome = 1#u8) :
    decision.terminal_code verified torn finishCount closed finish outcome = ok 2#u8 := by
  simp [decision.terminal_code, hv, ht, hc, hclosed, hf, ho]

theorem terminal_untrusted_infra (verified torn : Bool) (finishCount : Std.U64)
    (closed : Bool) (finish outcome : Std.U8)
    (h : verified = false ∨ torn = true ∨ finishCount ≠ 1#u64 ∨ closed = false) :
    decision.terminal_code verified torn finishCount closed finish outcome = ok 3#u8 := by
  rcases h with hv | ht | hc | hclosed
  · simp [decision.terminal_code, hv]
  · simp [decision.terminal_code, ht]
  · simp [decision.terminal_code, hc]
  · simp [decision.terminal_code, hclosed]

/-- Refusal: under the valid replay premises `verified = true`, `torn = false`,
`finish_count = 1`, `session_closed = true`, any `finish`/`outcome` pair outside
the three recognized pairs `(0,0)`, `(1,2)`, `(2,1)` maps to infrastructure
failure (`3`). Read as the complement of the routing cases above. -/
theorem terminal_unrecognized_pair (finish outcome : Std.U8)
    (h : ¬ ((finish = 0#u8 ∧ outcome = 0#u8) ∨
      (finish = 1#u8 ∧ outcome = 2#u8) ∨
      (finish = 2#u8 ∧ outcome = 1#u8))) :
    decision.terminal_code true false 1#u64 true finish outcome = ok 3#u8 := by
  by_cases h0 : finish = 0#u8
  · by_cases ho : outcome = 0#u8
    · exact absurd (Or.inl ⟨h0, ho⟩) h
    · simp [decision.terminal_code, h0, ho]
  · by_cases h1 : finish = 1#u8
    · by_cases ho : outcome = 2#u8
      · exact absurd (Or.inr (Or.inl ⟨h1, ho⟩)) h
      · simp [decision.terminal_code, h1, ho]
    · by_cases h2 : finish = 2#u8
      · by_cases ho : outcome = 1#u8
        · exact absurd (Or.inr (Or.inr ⟨h2, ho⟩)) h
        · simp [decision.terminal_code, h2, ho]
      · simp [decision.terminal_code, h0, h1, h2]

theorem selection_ready_spec (identity schedule exposure completion calibration : Bool)
    (h : decision.selection_ready identity schedule exposure completion calibration = ok true) :
    identity = true ∧ schedule = true ∧ exposure = true ∧ completion = true ∧ calibration = true := by
  cases identity <;> cases schedule <;> cases exposure <;> cases completion <;>
    cases calibration <;> simp [decision.selection_ready] at h ⊢

theorem score_step_rejects_out_of_range (count sum missing reward : Std.U64)
    (graded : Bool) (h : reward > 1000000#u64) :
    decision.score_step count sum missing graded reward = ok none := by
  simp [decision.score_step, h]

private theorem score_step_success_false (count sum missing reward : Std.U64)
    (nextCount nextSum nextMissing : Std.U64)
    (h : decision.score_step count sum missing false reward =
      ok (some (nextCount, nextSum, nextMissing))) :
    reward.val ≤ 1000000 ∧ nextCount.val = count.val + 1 ∧
      nextSum.val = sum.val ∧ nextMissing.val = missing.val + 1 := by
  have hcap : reward.val ≤ 1000000 := by
    by_contra hbad
    have hbad' : 1000000 < reward.val := by omega
    simp [decision.score_step, hbad'] at h
  have hcapNot : ¬ 1000000 < reward.val := by omega
  cases hcount : U64.checked_add count 1#u64 with
  | none => simp [decision.score_step, Aeneas.Std.lift, hcapNot, hcount] at h
  | some count' =>
    cases hsum : U64.checked_add sum 0#u64 with
    | none => simp [decision.score_step, Aeneas.Std.lift, hcapNot, hcount, hsum] at h
    | some sum' =>
      cases hmissing : U64.checked_add missing 1#u64 with
      | none => simp [decision.score_step, Aeneas.Std.lift, hcapNot, hcount, hsum, hmissing] at h
      | some missing' =>
        have htuple : (nextCount, nextSum, nextMissing) = (count', sum', missing') := by
          simpa [decision.score_step, Aeneas.Std.lift, hcapNot, hcount, hsum, hmissing] using h.symm
        cases htuple
        have hcountSpec := U64.checked_add_bv_spec count 1#u64
        have hsumSpec := U64.checked_add_bv_spec sum 0#u64
        have hmissingSpec := U64.checked_add_bv_spec missing 1#u64
        rw [hcount] at hcountSpec
        rw [hsum] at hsumSpec
        rw [hmissing] at hmissingSpec
        simp only at hcountSpec hsumSpec hmissingSpec
        rcases hcountSpec with ⟨_, hcountVal, _⟩
        rcases hsumSpec with ⟨_, hsumVal, _⟩
        rcases hmissingSpec with ⟨_, hmissingVal, _⟩
        refine ⟨hcap, hcountVal, ?_, hmissingVal⟩
        simpa using hsumVal

private theorem score_step_success_true (count sum missing reward : Std.U64)
    (nextCount nextSum nextMissing : Std.U64)
    (h : decision.score_step count sum missing true reward =
      ok (some (nextCount, nextSum, nextMissing))) :
    reward.val ≤ 1000000 ∧ nextCount.val = count.val + 1 ∧
      nextSum.val = sum.val + reward.val ∧ nextMissing.val = missing.val := by
  have hcap : reward.val ≤ 1000000 := by
    by_contra hbad
    have hbad' : 1000000 < reward.val := by omega
    simp [decision.score_step, hbad'] at h
  have hcapNot : ¬ 1000000 < reward.val := by omega
  cases hcount : U64.checked_add count 1#u64 with
  | none => simp [decision.score_step, Aeneas.Std.lift, hcapNot, hcount] at h
  | some count' =>
    cases hsum : U64.checked_add sum reward with
    | none => simp [decision.score_step, Aeneas.Std.lift, hcapNot, hcount, hsum] at h
    | some sum' =>
      cases hmissing : U64.checked_add missing 0#u64 with
      | none => simp [decision.score_step, Aeneas.Std.lift, hcapNot, hcount, hsum, hmissing] at h
      | some missing' =>
        have htuple : (nextCount, nextSum, nextMissing) = (count', sum', missing') := by
          simpa [decision.score_step, Aeneas.Std.lift, hcapNot, hcount, hsum, hmissing] using h.symm
        cases htuple
        have hcountSpec := U64.checked_add_bv_spec count 1#u64
        have hsumSpec := U64.checked_add_bv_spec sum reward
        have hmissingSpec := U64.checked_add_bv_spec missing 0#u64
        rw [hcount] at hcountSpec
        rw [hsum] at hsumSpec
        rw [hmissing] at hmissingSpec
        simp only at hcountSpec hsumSpec hmissingSpec
        rcases hcountSpec with ⟨_, hcountVal, _⟩
        rcases hsumSpec with ⟨_, hsumVal, _⟩
        rcases hmissingSpec with ⟨_, hmissingVal, _⟩
        refine ⟨hcap, hcountVal, hsumVal, ?_⟩
        simpa using hmissingVal

theorem score_step_success_shape (count sum missing reward : Std.U64) (graded : Bool)
    (nextCount nextSum nextMissing : Std.U64)
    (h : decision.score_step count sum missing graded reward =
      ok (some (nextCount, nextSum, nextMissing))) :
    reward.val ≤ 1000000 ∧ nextCount.val = count.val + 1 ∧
      nextSum.val = sum.val + (if graded then reward.val else 0) ∧
      nextMissing.val = missing.val + (if graded then 0 else 1) := by
  cases graded with
  | false =>
    have hf := score_step_success_false count sum missing reward nextCount nextSum nextMissing h
    simpa using hf
  | true =>
    have ht := score_step_success_true count sum missing reward nextCount nextSum nextMissing h
    simpa using ht

theorem score_step_accepts_when_adds_succeed (count sum missing reward : Std.U64)
    (graded : Bool) (nextCount nextSum nextMissing : Std.U64)
    (hcap : reward ≤ 1000000#u64)
    (hcount : U64.checked_add count 1#u64 = some nextCount)
    (hsum : U64.checked_add sum (if graded then reward else 0#u64) = some nextSum)
    (hmissing : U64.checked_add missing (if graded then 0#u64 else 1#u64) = some nextMissing) :
    decision.score_step count sum missing graded reward =
      ok (some (nextCount, nextSum, nextMissing)) := by
  have hcapVal : reward.val ≤ 1000000 := by simpa using hcap
  have hnot : ¬ 1000000 < reward.val := by omega
  cases graded with
  | false =>
    simp at hsum hmissing
    simp [decision.score_step, Aeneas.Std.lift, hnot, hcount, hsum, hmissing]
  | true =>
    simp at hsum hmissing
    simp [decision.score_step, Aeneas.Std.lift, hnot, hcount, hsum, hmissing]

theorem score_step_refuses_count_overflow (count sum missing reward : Std.U64)
    (graded : Bool) (hcap : reward ≤ 1000000#u64)
    (hcount : U64.checked_add count 1#u64 = none) :
    decision.score_step count sum missing graded reward = ok none := by
  have hcapVal : reward.val ≤ 1000000 := by simpa using hcap
  have hnot : ¬ 1000000 < reward.val := by omega
  simp [decision.score_step, Aeneas.Std.lift, hnot, hcount]

theorem score_step_refuses_sum_overflow (count sum missing reward : Std.U64)
    (graded : Bool) (hcap : reward ≤ 1000000#u64)
    (hcount : ∃ value, U64.checked_add count 1#u64 = some value)
    (hsum : U64.checked_add sum (if graded then reward else 0#u64) = none) :
    decision.score_step count sum missing graded reward = ok none := by
  rcases hcount with ⟨count', hc⟩
  have hcapVal : reward.val ≤ 1000000 := by simpa using hcap
  have hnot : ¬ 1000000 < reward.val := by omega
  cases graded with
  | false =>
    simp at hsum
    simp [decision.score_step, Aeneas.Std.lift, hnot, hc, hsum]
  | true =>
    simp at hsum
    simp [decision.score_step, Aeneas.Std.lift, hnot, hc, hsum]

theorem score_step_refuses_missing_overflow (count sum missing reward : Std.U64)
    (graded : Bool) (hcap : reward ≤ 1000000#u64)
    (hcount : ∃ value, U64.checked_add count 1#u64 = some value)
    (hsum : ∃ value, U64.checked_add sum (if graded then reward else 0#u64) = some value)
    (hmissing : U64.checked_add missing (if graded then 0#u64 else 1#u64) = none) :
    decision.score_step count sum missing graded reward = ok none := by
  rcases hcount with ⟨count', hc⟩
  rcases hsum with ⟨sum', hs⟩
  have hcapVal : reward.val ≤ 1000000 := by simpa using hcap
  have hnot : ¬ 1000000 < reward.val := by omega
  cases graded with
  | false =>
    simp at hs hmissing
    simp [decision.score_step, Aeneas.Std.lift, hnot, hc, hs, hmissing]
  | true =>
    simp at hs hmissing
    simp [decision.score_step, Aeneas.Std.lift, hnot, hc, hs, hmissing]

theorem fixed_score_rejects_empty (passed total : Std.U32) (h : total = 0#u32) :
    decision.fixed_score_micros passed total = ok none := by
  simp [decision.fixed_score_micros, h]

theorem fixed_score_rejects_overcount (passed total : Std.U32) (h : passed > total) :
    decision.fixed_score_micros passed total = ok none := by
  simp [decision.fixed_score_micros, h]

theorem fixed_score_micros_floor (passed total : Std.U32)
    (hpassed : passed.val ≤ total.val) (htotal : 0 < total.val) :
    ∃ score, decision.fixed_score_micros passed total = ok (some score) ∧
      score.val = passed.val * 1000000 / total.val := by
  have htotalNe : total ≠ 0#u32 := by
    intro hzero
    have hz : total.val = 0 := by simpa using congrArg UScalar.val hzero
    omega
  have hp64 : (UScalar.cast .U64 passed).val = passed.val := U32.cast_U64_val_eq passed
  have ht64 : (UScalar.cast .U64 total).val = total.val := U32.cast_U64_val_eq total
  have hmulBound : (UScalar.cast .U64 passed).val * 1000000 ≤ U64.max := by
    calc
      (UScalar.cast .U64 passed).val * 1000000 = passed.val * 1000000 := by rw [hp64]
      _ ≤ 4294967295 * 1000000 := Nat.mul_le_mul_right _ (U32.le_max passed)
      _ ≤ U64.max := by norm_num [U64.max, UScalar.max, U64.numBits]
  obtain ⟨product, hmul, hmulSpec⟩ := WP.spec_imp_exists
    (U64.mul_bv_spec (x := UScalar.cast .U64 passed) (y := 1000000#u64) hmulBound)
  obtain ⟨quotient, hdiv, hdivSpec⟩ := WP.spec_imp_exists
    (U64.div_bv_spec product (y := UScalar.cast .U64 total) (by rw [ht64]; exact htotal.ne'))
  have hproductVal : product.val = passed.val * 1000000 := by
    rcases hmulSpec with ⟨hval, _⟩
    simpa [hp64] using hval
  have hquotientVal : quotient.val = passed.val * 1000000 / total.val := by
    rcases hdivSpec with ⟨hval, _⟩
    rw [hproductVal, ht64] at hval
    exact hval
  have hquotientBound : quotient.val ≤ 1000000 := by
    rw [hquotientVal]
    exact Nat.div_le_of_le_mul (Nat.mul_le_mul_right _ hpassed)
  have hcastScore : (UScalar.cast .U32 quotient).val = quotient.val := by
    rw [UScalar.cast_val_eq]
    apply Nat.mod_eq_of_lt
    have hmax : quotient.val ≤ U32.max := by
      calc
        quotient.val ≤ 1000000 := hquotientBound
        _ ≤ U32.max := by norm_num [U32.max, UScalar.max, U32.numBits]
    have hmaxVal : U32.max = 4294967295 := by norm_num [U32.max, UScalar.max, U32.numBits]
    rw [hmaxVal] at hmax
    norm_num [U32.numBits] at hmax ⊢
    omega
  have hnot : ¬ total.val < passed.val := by omega
  refine ⟨UScalar.cast .U32 quotient, ?_, ?_⟩
  · unfold decision.fixed_score_micros
    rw [if_neg htotalNe]
    rw [if_neg (by simpa using hnot)]
    simp only [Aeneas.Std.lift, bind_tc_ok, hmul, hdiv]
  · simpa [hcastScore] using hquotientVal

/-! ### `choose_suffix_cut` — boundary-bitmap cut selection

Contract (README): for the admitted domain the returned index lies in
`[protected_prefix, max(protected_prefix, total_messages - desired_keep)]`, is
marked safe by the bitmap, and is the greatest safe index through that target.
The wire scanner that populates the bitmap is a named, tested trust boundary and
is not proved here. The loop is discharged with the decreasing `usize`-index
invariant below. -/

/-- An index is marked safe by the boundary bitmap. -/
def CutSafe (safe_boundaries : Slice Bool) (j : Nat) : Prop :=
  safe_boundaries.val[j]? = some true

/-- An in-bounds slice read succeeds with the list element. -/
theorem slice_index_eq {α} (v : Slice α) (k : Std.Usize) (hk : k.val < v.val.length) :
    Slice.index_usize v k = ok v.val[k.val] := by
  simp only [Slice.index_usize, Slice.getElem?_Usize_eq, List.getElem?_eq_getElem hk]

/-- Checked `usize` addition succeeds exactly below `Usize.max`. -/
theorem usize_add_eq (x y : Std.Usize) (h : x.val + y.val ≤ Usize.max) :
    ∃ z, x + y = ok z ∧ z.val = x.val + y.val := by
  obtain ⟨z, hz, hzval⟩ := WP.spec_imp_exists
    (Usize.add_spec (x := x) (y := y) (by simpa using h))
  exact ⟨z, hz, by simpa using hzval⟩

/-- `saturating_sub` on `usize` is truncated subtraction on the carried value. -/
theorem usize_saturating_sub_val (x y : Std.Usize) :
    (core.num.Usize.saturating_sub x y).val = x.val - y.val := by
  show (UScalar.saturating_sub x y).val = x.val - y.val
  rw [UScalar.saturating_sub]
  simp only [UScalar.val]
  rw [BitVec.toNat_ofNat]
  rw [Nat.max_eq_right (Nat.zero_le _)]
  rw [Nat.mod_eq_of_lt]
  exact lt_of_le_of_lt (Nat.sub_le _ _) x.bv.isLt

/-- The bitmap scan: from `(protected_prefix, idx0)` the loop returns a selected
index that is bounded by `[protected_prefix, target]`, marked safe, and greatest
among safe indices through `target`. -/
theorem choose_suffix_cut_loop_spec (safe_boundaries : Slice Bool)
    (target protected_prefix idx0 : Std.Usize)
    (hlen : target.val < safe_boundaries.val.length)
    (hidx0 : idx0.val = protected_prefix.val + 1)
    (htarget_ge : protected_prefix.val ≤ target.val)
    (hbit : CutSafe safe_boundaries protected_prefix.val) :
    ∃ cut, conversation.choose_suffix_cut_loop safe_boundaries target protected_prefix idx0 = ok cut ∧
      protected_prefix.val ≤ cut.val ∧ cut.val ≤ target.val ∧
      CutSafe safe_boundaries cut.val ∧
      (∀ j, protected_prefix.val ≤ j → j ≤ target.val → CutSafe safe_boundaries j → j ≤ cut.val) := by
  have h := loop.spec_decr_nat
    (measure := fun s : Std.Usize × Std.Usize => target.val + 1 - s.2.val)
    (inv := fun s : Std.Usize × Std.Usize =>
      protected_prefix.val ≤ s.1.val ∧ s.1.val ≤ target.val ∧ s.1.val < s.2.val ∧
      CutSafe safe_boundaries s.1.val ∧ s.2.val ≤ target.val + 1 ∧
      (∀ j, protected_prefix.val ≤ j → j < s.2.val → CutSafe safe_boundaries j → j ≤ s.1.val))
    (post := fun cut =>
      protected_prefix.val ≤ cut.val ∧ cut.val ≤ target.val ∧
      CutSafe safe_boundaries cut.val ∧
      (∀ j, protected_prefix.val ≤ j → j ≤ target.val → CutSafe safe_boundaries j → j ≤ cut.val))
    (body := fun s : Std.Usize × Std.Usize =>
      conversation.choose_suffix_cut_loop.body safe_boundaries target s.1 s.2)
    (x := (protected_prefix, idx0))
    (hBody := by
      rintro ⟨sel, idx⟩ hst
      change protected_prefix.val ≤ sel.val ∧ sel.val ≤ target.val ∧ sel.val < idx.val ∧
        CutSafe safe_boundaries sel.val ∧ idx.val ≤ target.val + 1 ∧
        (∀ j, protected_prefix.val ≤ j → j < idx.val → CutSafe safe_boundaries j → j ≤ sel.val) at hst
      rcases hst with ⟨hge, hle, hlt, hsafe, hidxle, hmax⟩
      rw [WP.spec_equiv_exists]
      simp only [conversation.choose_suffix_cut_loop.body]
      split_ifs with hcmp
      · have hcmp' : idx.val ≤ target.val := by simpa using hcmp
        have hidxlen : idx.val < safe_boundaries.val.length := lt_of_le_of_lt hcmp' hlen
        rw [slice_index_eq safe_boundaries idx hidxlen]
        simp only [Bind.bind, bind_ok]
        have hmaxAdd : idx.val + (1#usize).val ≤ Usize.max := by
          have hprop := Slice.property safe_boundaries
          have hone : (1#usize).val = 1 := by simp
          omega
        obtain ⟨zi, hzi, hzival⟩ := usize_add_eq idx 1#usize hmaxAdd
        have hzival' : zi.val = idx.val + 1 := by simpa using hzival
        by_cases hb : safe_boundaries.val[idx.val] = true
        · rw [if_pos hb]
          simp only [bind_ok]
          rw [hzi]
          simp only [bind_ok]
          refine ⟨ControlFlow.cont (idx, zi), rfl, ?_⟩
          show (protected_prefix.val ≤ idx.val ∧ idx.val ≤ target.val ∧ idx.val < zi.val ∧
              CutSafe safe_boundaries idx.val ∧ zi.val ≤ target.val + 1 ∧
              (∀ j, protected_prefix.val ≤ j → j < zi.val → CutSafe safe_boundaries j → j ≤ idx.val)) ∧
            target.val + 1 - zi.val < target.val + 1 - idx.val
          constructor
          · refine ⟨?_, hcmp', ?_, ?_, ?_, ?_⟩
            · omega
            · omega
            · simpa [CutSafe, List.getElem?_eq_getElem hidxlen] using hb
            · omega
            · intro j hj1 hj2 hjsafe
              have hjle : j ≤ idx.val := by omega
              rcases Nat.lt_or_eq_of_le hjle with hjlt | hjeq
              · exact le_trans (hmax j hj1 hjlt hjsafe) (by omega)
              · omega
          · omega
        · rw [if_neg hb]
          simp only [bind_ok]
          rw [hzi]
          simp only [bind_ok]
          refine ⟨ControlFlow.cont (sel, zi), rfl, ?_⟩
          show (protected_prefix.val ≤ sel.val ∧ sel.val ≤ target.val ∧ sel.val < zi.val ∧
              CutSafe safe_boundaries sel.val ∧ zi.val ≤ target.val + 1 ∧
              (∀ j, protected_prefix.val ≤ j → j < zi.val → CutSafe safe_boundaries j → j ≤ sel.val)) ∧
            target.val + 1 - zi.val < target.val + 1 - idx.val
          constructor
          · refine ⟨hge, hle, ?_, hsafe, ?_, ?_⟩
            · omega
            · omega
            · intro j hj1 hj2 hjsafe
              have hjle : j ≤ idx.val := by omega
              rcases Nat.lt_or_eq_of_le hjle with hjlt | hjeq
              · exact hmax j hj1 hjlt hjsafe
              · exfalso
                have h' : safe_boundaries.val[idx.val]? = some true := by
                  have hh : safe_boundaries.val[j]? = some true := hjsafe
                  rw [hjeq] at hh
                  exact hh
                have hcontra : safe_boundaries.val[idx.val] = true := by
                  simpa [List.getElem?_eq_getElem hidxlen] using h'
                exact hb hcontra
          · omega
      · have hcmp' : target.val < idx.val := by
          simp only [UScalar.le_equiv, not_le] at hcmp
          exact hcmp
        refine ⟨ControlFlow.done sel, rfl, ?_⟩
        show protected_prefix.val ≤ sel.val ∧ sel.val ≤ target.val ∧
          CutSafe safe_boundaries sel.val ∧
          (∀ j, protected_prefix.val ≤ j → j ≤ target.val → CutSafe safe_boundaries j → j ≤ sel.val)
        exact ⟨hge, hle, hsafe, fun j hj1 hj2 hjsafe => hmax j hj1 (by omega) hjsafe⟩)
    (hInv := by
      change protected_prefix.val ≤ protected_prefix.val ∧ protected_prefix.val ≤ target.val ∧
        protected_prefix.val < idx0.val ∧ CutSafe safe_boundaries protected_prefix.val ∧
        idx0.val ≤ target.val + 1 ∧
        (∀ j, protected_prefix.val ≤ j → j < idx0.val → CutSafe safe_boundaries j → j ≤ protected_prefix.val)
      refine ⟨le_rfl, htarget_ge, ?_, hbit, ?_, ?_⟩
      · omega
      · omega
      · intro j hj1 hj2 _
        omega)
  exact WP.spec_imp_exists h

/-- Top-level `choose_suffix_cut` contract on the admitted domain. -/
theorem choose_suffix_cut_spec (total_messages protected_prefix desired_keep : Std.Usize)
    (safe_boundaries : Slice Bool)
    (hprefix : protected_prefix.val ≤ total_messages.val)
    (hlen : total_messages.val < safe_boundaries.val.length)
    (hbit : CutSafe safe_boundaries protected_prefix.val) :
    ∃ cut, conversation.choose_suffix_cut total_messages protected_prefix desired_keep safe_boundaries
        = ok (some cut) ∧
      protected_prefix.val ≤ cut.val ∧
      cut.val ≤ max protected_prefix.val (total_messages.val - desired_keep.val) ∧
      CutSafe safe_boundaries cut.val ∧
      (∀ j, protected_prefix.val ≤ j → j ≤ total_messages.val - desired_keep.val →
        CutSafe safe_boundaries j → j ≤ cut.val) := by
  have hplen : protected_prefix.val < safe_boundaries.val.length :=
    Nat.lt_of_le_of_lt hprefix hlen
  have hbtrue : safe_boundaries.val[protected_prefix.val] = true := by
    change safe_boundaries.val[protected_prefix.val]? = some true at hbit
    have := List.getElem?_eq_getElem hplen
    rw [this] at hbit
    exact Option.some.inj hbit
  have hg1 : ¬ (protected_prefix > total_messages) := by
    intro hh; simp only [gt_iff_lt, UScalar.lt_equiv] at hh; omega
  have hg2 : ¬ (Slice.len safe_boundaries ≤ total_messages) := by
    simp only [UScalar.le_equiv, Slice.len_val, Slice.length]
    exact Nat.not_le.mpr hlen
  have hmaxAdd : protected_prefix.val + (1#usize).val ≤ Usize.max := by
    have hprop := Slice.property safe_boundaries
    have hone : (1#usize).val = 1 := by simp
    omega
  obtain ⟨zi, hzi, hzival⟩ := usize_add_eq protected_prefix 1#usize hmaxAdd
  have hzival' : zi.val = protected_prefix.val + 1 := by simpa using hzival
  have hred : conversation.choose_suffix_cut total_messages protected_prefix desired_keep safe_boundaries
      = (do
          let requested ← lift (core.num.Usize.saturating_sub total_messages desired_keep)
          let target ← if requested < protected_prefix then ok protected_prefix else ok requested
          let selected ← conversation.choose_suffix_cut_loop safe_boundaries target protected_prefix zi
          ok (some selected)) := by
    unfold conversation.choose_suffix_cut
    rw [if_neg hg1]
    dsimp only
    rw [if_neg hg2]
    rw [slice_index_eq safe_boundaries protected_prefix hplen, hbtrue]
    simp only [Aeneas.Std.lift, bind_tc_ok, if_true]
    rw [hzi]
    simp only [bind_tc_ok]
  by_cases hcase : (core.num.Usize.saturating_sub total_messages desired_keep) < protected_prefix
  · have hreqval : (core.num.Usize.saturating_sub total_messages desired_keep).val =
        total_messages.val - desired_keep.val := usize_saturating_sub_val _ _
    have hlt : total_messages.val - desired_keep.val < protected_prefix.val := by
      rw [← hreqval]; exact hcase
    obtain ⟨cut, hloop, hge, hle, hsafe, hmax⟩ :=
      choose_suffix_cut_loop_spec safe_boundaries protected_prefix protected_prefix zi
        hplen hzival' (le_refl _) hbit
    refine ⟨cut, ?_, hge, ?_, hsafe, ?_⟩
    · rw [hred]
      simp only [Aeneas.Std.lift, bind_tc_ok]
      rw [if_pos hcase]
      simp only [bind_tc_ok]
      rw [hloop]
      simp only [bind_tc_ok]
    · have hmaxu : max protected_prefix.val (total_messages.val - desired_keep.val) =
          protected_prefix.val := Nat.max_eq_left (le_of_lt hlt)
      rw [hmaxu]; exact hle
    · intro j hj1 hj2 _; omega
  · have hreqval : (core.num.Usize.saturating_sub total_messages desired_keep).val =
        total_messages.val - desired_keep.val := usize_saturating_sub_val _ _
    have hge_req : protected_prefix.val ≤
        (core.num.Usize.saturating_sub total_messages desired_keep).val := Nat.not_lt.mp hcase
    have htargetlen : (core.num.Usize.saturating_sub total_messages desired_keep).val <
        safe_boundaries.val.length :=
      lt_of_le_of_lt (by rw [hreqval]; exact Nat.sub_le _ _) hlen
    obtain ⟨cut, hloop, hge, hle, hsafe, hmax⟩ :=
      choose_suffix_cut_loop_spec safe_boundaries
        (core.num.Usize.saturating_sub total_messages desired_keep) protected_prefix zi
        htargetlen hzival' hge_req hbit
    refine ⟨cut, ?_, hge, ?_, hsafe, ?_⟩
    · rw [hred]
      simp only [Aeneas.Std.lift, bind_tc_ok]
      rw [if_neg hcase]
      simp only [bind_tc_ok]
      rw [hloop]
      simp only [bind_tc_ok]
    · have hmaxu : max protected_prefix.val (total_messages.val - desired_keep.val) =
          total_messages.val - desired_keep.val :=
        Nat.max_eq_right (by rw [← hreqval]; exact hge_req)
      rw [hmaxu, ← hreqval]; exact hle
    · intro j hj1 hj2 hjsafe
      exact hmax j hj1 (by rw [hreqval]; exact hj2) hjsafe

/-! ### `choose_suffix_cut` — invalid-domain refusals and a checked witness

Each refusal negates exactly one premise of `choose_suffix_cut_spec`:
`protected_prefix` beyond `total_messages`; a bitmap whose length does not exceed
`total_messages`; and an unset protected bit on the admitted prefix/length
domain. The witness is a concrete bitmap at the extracted types whose selected
cut `3` is strictly beyond the protected prefix `2` and is itself marked safe.
The selected value is derived through `choose_suffix_cut_spec` because the
extracted `loop` is `partial_fixpoint` and has no definitional evaluation. -/

/-- Refusal: `total_messages.val < protected_prefix.val` (the protected prefix is
beyond the message count) returns `None`, independent of `desired_keep` and the
bitmap. -/
theorem choose_suffix_cut_refuses_prefix_beyond
    (total_messages protected_prefix desired_keep : Std.Usize) (safe_boundaries : Slice Bool)
    (h : total_messages.val < protected_prefix.val) :
    conversation.choose_suffix_cut total_messages protected_prefix desired_keep safe_boundaries = ok none := by
  have hg : protected_prefix > total_messages := by
    simp only [gt_iff_lt, UScalar.lt_equiv]; exact h
  simp [conversation.choose_suffix_cut, hg]

/-- Refusal: a bitmap no longer than `total_messages` fails the length
precondition (`safe_boundaries.val.length ≤ total_messages.val`) and returns
`None`. -/
theorem choose_suffix_cut_refuses_short_bitmap
    (total_messages protected_prefix desired_keep : Std.Usize) (safe_boundaries : Slice Bool)
    (hprefix : protected_prefix.val ≤ total_messages.val)
    (hlen : safe_boundaries.val.length ≤ total_messages.val) :
    conversation.choose_suffix_cut total_messages protected_prefix desired_keep safe_boundaries = ok none := by
  have hg1 : ¬ (protected_prefix > total_messages) := by
    intro hh; simp only [gt_iff_lt, UScalar.lt_equiv] at hh; omega
  have hg2 : Slice.len safe_boundaries ≤ total_messages := by
    simp only [UScalar.le_equiv, Slice.len_val, Slice.length]; exact hlen
  simp [conversation.choose_suffix_cut, hg1, hg2]

/-- Refusal: on the admitted prefix/length domain
(`protected_prefix.val ≤ total_messages.val` and
`total_messages.val < safe_boundaries.val.length`), an unset protected bit
(`¬ CutSafe safe_boundaries protected_prefix.val`, the same premise
`choose_suffix_cut_spec` consumes) returns `None`. -/
theorem choose_suffix_cut_refuses_bit_unset
    (total_messages protected_prefix desired_keep : Std.Usize) (safe_boundaries : Slice Bool)
    (hprefix : protected_prefix.val ≤ total_messages.val)
    (hlen : total_messages.val < safe_boundaries.val.length)
    (hbit : ¬ CutSafe safe_boundaries protected_prefix.val) :
    conversation.choose_suffix_cut total_messages protected_prefix desired_keep safe_boundaries = ok none := by
  have hg1 : ¬ (protected_prefix > total_messages) := by
    intro hh; simp only [gt_iff_lt, UScalar.lt_equiv] at hh; omega
  have hg2 : ¬ (Slice.len safe_boundaries ≤ total_messages) := by
    simp only [UScalar.le_equiv, Slice.len_val, Slice.length]; exact Nat.not_le.mpr hlen
  have hplen : protected_prefix.val < safe_boundaries.val.length := Nat.lt_of_le_of_lt hprefix hlen
  have hb : safe_boundaries.val[protected_prefix.val] = false := by
    cases hbval : safe_boundaries.val[protected_prefix.val] with
    | false => rfl
    | true =>
      exact absurd (show CutSafe safe_boundaries protected_prefix.val from by
        unfold CutSafe
        rw [List.getElem?_eq_getElem hplen, hbval]) hbit
  have hindex : Slice.index_usize safe_boundaries protected_prefix = ok false := by
    rw [slice_index_eq safe_boundaries protected_prefix hplen, hb]
  simp [conversation.choose_suffix_cut, hg1, hg2, hindex]

/-- Concrete bitmap for the checked witness: the latest safe index through the
requested target `3` is `3`, strictly beyond the protected prefix `2`. -/
def witnessBoundaries : Slice Bool :=
  Slice.from [false, false, true, true, false, true] (by scalar_tac)

/-- Joint checked witness at the extracted types: for `total_messages = 5`,
`protected_prefix = 2`, `desired_keep = 2` and the concrete bitmap above, the
selected cut is `3`, with `3 > 2` and the cut index marked safe. -/
theorem choose_suffix_cut_checked_witness :
    (3#usize).val > (2#usize).val ∧
    CutSafe witnessBoundaries (3#usize).val ∧
    conversation.choose_suffix_cut 5#usize 2#usize 2#usize witnessBoundaries = ok (some 3#usize) := by
  have hsafe2 : CutSafe witnessBoundaries (2#usize).val := by
    simp [CutSafe, witnessBoundaries, Slice.from_val]
  have hsafe3 : CutSafe witnessBoundaries (3#usize).val := by
    simp [CutSafe, witnessBoundaries, Slice.from_val]
  have hprefix : (2#usize).val ≤ (5#usize).val := by decide
  have hlen : (5#usize).val < witnessBoundaries.val.length := by
    simp [witnessBoundaries, Slice.from_val]
  obtain ⟨cut, hcut, _, hle, _, hmax⟩ :=
    choose_suffix_cut_spec 5#usize 2#usize 2#usize witnessBoundaries hprefix hlen hsafe2
  have hle3 : cut.val ≤ 3 := by simpa using hle
  have hge3 : 3 ≤ cut.val := hmax 3 (by decide) (by decide) hsafe3
  have hcutval : cut = 3#usize := by
    apply UScalar.eq_of_val_eq
    have h3 : (3#usize).val = 3 := by decide
    rw [h3]
    omega
  rw [hcutval] at hcut
  exact ⟨by decide, hsafe3, hcut⟩

/-! ### Ring-0 oracle frame admission (`crates/intent-cli/src/evaluation/frame_admission.rs`)

The relay admits a worker frame only when it is the unique authenticated
response to the outstanding request. The property is total: every other input
is a typed refusal. -/

/-- `Admitted` holds exactly on an outstanding request whose id matches and
whose authentication tag is valid. -/
theorem admit_frame_spec (outstanding : Option Std.U64) (frame_id : Std.U64) (tag_ok : Bool) :
    frame_admission.admit_frame outstanding frame_id tag_ok =
        ok frame_admission.FrameVerdict.Admitted ↔
      outstanding = some frame_id ∧ tag_ok = true := by
  cases outstanding with
  | none => simp [frame_admission.admit_frame]
  | some expected =>
    by_cases hid : frame_id = expected
    · subst hid
      cases tag_ok <;> simp [frame_admission.admit_frame]
    · have hsym : expected ≠ frame_id := fun h => hid h.symm
      simp [frame_admission.admit_frame, hid, hsym]

/-- A frame with no outstanding request is `Unsolicited`. -/
theorem admit_frame_no_outstanding (frame_id : Std.U64) (tag_ok : Bool) :
    frame_admission.admit_frame none frame_id tag_ok =
      ok frame_admission.FrameVerdict.Unsolicited := by
  simp [frame_admission.admit_frame]

/-- An invalid tag on the outstanding request is `Unauthenticated` — never
`Admitted`. This is the refusal half of the property. -/
theorem admit_frame_needs_tag (expected : Std.U64) :
    frame_admission.admit_frame (some expected) expected false =
      ok frame_admission.FrameVerdict.Unauthenticated := by
  simp [frame_admission.admit_frame]


/-! ### `ineligible` — the D15 refusal order -/

theorem ineligible_spec (has_evidence identity_matches : Bool)
    (expires_at_us now_us : Std.I64) :
    deployment.ineligible has_evidence identity_matches expires_at_us now_us = ok none ↔
      has_evidence = true ∧ identity_matches = true ∧ ¬ (expires_at_us ≤ now_us) := by
  constructor
  · intro h
    by_cases h0 : has_evidence = true
    · by_cases h1 : identity_matches = true
      · by_cases h2 : expires_at_us ≤ now_us
        · exact absurd h (by simp [deployment.ineligible, h0, h1, h2])
        · exact ⟨h0, h1, h2⟩
      · exact absurd h (by simp [deployment.ineligible, h0, h1])
    · exact absurd h (by simp [deployment.ineligible, h0])
  · rintro ⟨h0, h1, h2⟩
    simp [deployment.ineligible, h0, h1, h2]

theorem ineligible_superseded_first (identity_matches : Bool)
    (expires_at_us now_us : Std.I64) (h : identity_matches = false) :
    deployment.ineligible true identity_matches expires_at_us now_us =
      ok (some deployment.Ineligible.SupersededContract) := by
  simp [deployment.ineligible, h]

theorem ineligible_val_spec (has_evidence identity_matches : Bool)
    (expires_at_us now_us : Std.I64) :
    deployment.ineligible has_evidence identity_matches expires_at_us now_us = ok none ↔
      has_evidence = true ∧ identity_matches = true ∧ now_us.val < expires_at_us.val := by
  constructor
  · intro h
    obtain ⟨h0, h1, h2⟩ :=
      (ineligible_spec has_evidence identity_matches expires_at_us now_us).mp h
    exact ⟨h0, h1, lt_of_not_ge h2⟩
  · intro h
    refine (ineligible_spec has_evidence identity_matches expires_at_us now_us).mpr
      ⟨h.1, h.2.1, ?_⟩
    exact fun hc => absurd hc (not_le_of_gt h.2.2)

/-! ### `hard_axes_pass` — the D16 admission conjunction

The extracted comparison is the derived `PartialEq` over the three-value verdict,
and it reads the `isize` discriminant, so it is `true` exactly on equal
constructors. `hard_axes_pass` is the five-fold conjunction of that comparison
against `Pass`, which the specification below discharges over all `3^5` verdict
vectors — the totality the register row claims. -/

/-- Two verdicts compare `true` exactly when they are the same constructor. -/
theorem axis_verdict_eq_iff (x y : hard_axis.AxisVerdict) :
    hard_axis.AxisVerdict.Insts.CoreCmpPartialEqAxisVerdict.eq x y = ok true ↔ x = y := by
  cases x <;> cases y <;> simp
    [hard_axis.AxisVerdict.Insts.CoreCmpPartialEqAxisVerdict.eq,
      hard_axis.AxisVerdict.read_discriminant]

/-- `hard_axes_pass` holds exactly when every one of the five arguments is
`Pass`; `Fail` and `Unknown` are alike ineligible, and no argument can offset
another. -/
theorem hard_axes_pass_spec (a₀ a₁ a₂ a₃ a₄ : hard_axis.AxisVerdict) :
    hard_axis.hard_axes_pass a₀ a₁ a₂ a₃ a₄ = ok true ↔
      a₀ = hard_axis.AxisVerdict.Pass ∧ a₁ = hard_axis.AxisVerdict.Pass ∧
      a₂ = hard_axis.AxisVerdict.Pass ∧ a₃ = hard_axis.AxisVerdict.Pass ∧
      a₄ = hard_axis.AxisVerdict.Pass := by
  cases a₀ <;> cases a₁ <;> cases a₂ <;> cases a₃ <;> cases a₄ <;>
    simp [hard_axis.hard_axes_pass,
      hard_axis.AxisVerdict.Insts.CoreCmpPartialEqAxisVerdict.eq,
      hard_axis.AxisVerdict.read_discriminant]

/-! ### `first_eligible` — the positional choice -/

/-- The eligibility bitmap read at a position: the position is inside the vector
and carries `true`. -/
def EligibleAt (eligible : Slice Bool) (j : Nat) : Prop :=
  eligible.val[j]? = some true

/-- The complement, at a position inside the vector: the element is `false`. -/
def IneligibleAt (eligible : Slice Bool) (j : Nat) : Prop :=
  eligible.val[j]? = some false

/-- `EligibleAt`, read in bounds. The length is a conclusion, not a premise. -/
theorem EligibleAt.in_bounds {eligible : Slice Bool} {j : Nat}
    (h : EligibleAt eligible j) :
    j < eligible.val.length ∧ ∀ (hj : j < eligible.val.length), eligible.val[j]'hj = true := by
  have hj : j < eligible.val.length := by
    by_contra hj'
    have hn : eligible.val[j]? = none := List.getElem?_eq_none (by omega)
    rw [h] at hn
    cases hn
  refine ⟨hj, ?_⟩
  intro hk
  have hsym := (List.getElem?_eq_getElem hk).symm
  rw [h] at hsym
  exact Option.some.inj hsym

/-- `IneligibleAt`, read in bounds. -/
theorem IneligibleAt.in_bounds {eligible : Slice Bool} {j : Nat}
    (h : IneligibleAt eligible j) :
    j < eligible.val.length ∧ ∀ (hj : j < eligible.val.length), eligible.val[j]'hj = false := by
  have hj : j < eligible.val.length := by
    by_contra hj'
    have hn : eligible.val[j]? = none := List.getElem?_eq_none (by omega)
    rw [h] at hn
    cases hn
  refine ⟨hj, ?_⟩
  intro hk
  have hsym := (List.getElem?_eq_getElem hk).symm
  rw [h] at hsym
  exact Option.some.inj hsym

/-- One position is never both eligible and ineligible. -/
theorem not_eligible_ineligible {eligible : Slice Bool} {j : Nat}
    (he : EligibleAt eligible j) (hi : IneligibleAt eligible j) : False := by
  have hj := (EligibleAt.in_bounds he).1
  have hsym := (List.getElem?_eq_getElem hj).symm
  have hT : eligible.val[j]'hj = true := Option.some.inj (by rw [he] at hsym; exact hsym)
  have hF : eligible.val[j]'hj = false := Option.some.inj (by rw [hi] at hsym; exact hsym)
  rw [hT] at hF
  exact absurd hF (by simp)

/-- The scan from `index`, discharged with the decreasing-index invariant: a
`none` result means every position in `[index, length)` is false, and a `some i`
result means `i` is eligible with every earlier position from `index` false. -/
private theorem first_eligible_loop_core (eligible : Slice Bool) (index : Std.Usize)
    (hinv : index.val ≤ eligible.val.length) :
    deployment.first_eligible_loop eligible index ⦃ (r : Option Std.Usize) =>
      match r with
      | none => ∀ j, index.val ≤ j → j < eligible.val.length → IneligibleAt eligible j
      | some i => index.val ≤ i.val ∧ EligibleAt eligible i.val ∧
          ∀ j, index.val ≤ j → j < i.val → IneligibleAt eligible j ⦄ := by
  apply loop.spec_decr_nat
    (measure := fun idx => eligible.val.length - idx.val)
    (inv := fun idx => index.val ≤ idx.val ∧ idx.val ≤ eligible.val.length ∧
      ∀ j, index.val ≤ j → j < idx.val → IneligibleAt eligible j)
    (body := fun idx => deployment.first_eligible_loop.body eligible idx)
  · rintro idx hidx
    rw [WP.spec_equiv_exists]
    simp only [deployment.first_eligible_loop.body]
    split_ifs with hcmp
    · have hcmp' : idx.val < eligible.val.length := by
        simpa only [UScalar.lt_equiv, Slice.len_val] using hcmp
      rw [slice_index_eq eligible idx hcmp']
      simp only [Bind.bind, bind_ok]
      by_cases hb : eligible.val[idx.val]'hcmp' = true
      · rw [if_pos hb]
        refine ⟨ControlFlow.done (some idx), rfl, ?_⟩
        have hElig : EligibleAt eligible idx.val := by
          unfold EligibleAt
          rw [List.getElem?_eq_getElem hcmp']
          simp only [hb]
        exact ⟨hidx.1, hElig, hidx.2.2⟩
      · rw [if_neg hb]
        have hInelig : IneligibleAt eligible idx.val := by
          unfold IneligibleAt
          rw [List.getElem?_eq_getElem hcmp']
          simp only [hb]
        have hprop := Slice.property eligible
        have hone : (1#usize).val = 1 := by decide
        have hmaxAdd : idx.val + (1#usize).val ≤ Usize.max := by omega
        obtain ⟨zi, hzi, hzival⟩ := usize_add_eq idx 1#usize hmaxAdd
        have hzival' : zi.val = idx.val + 1 := by simpa using hzival
        rw [hzi]
        simp only [bind_ok]
        refine ⟨ControlFlow.cont zi, rfl, ?_⟩
        show (index.val ≤ zi.val ∧ zi.val ≤ eligible.val.length ∧
          ∀ j, index.val ≤ j → j < zi.val → IneligibleAt eligible j) ∧
          eligible.val.length - zi.val < eligible.val.length - idx.val
        refine ⟨⟨by omega, by omega, ?_⟩, by omega⟩
        intro j hj1 hj2
        have hjle : j ≤ idx.val := by omega
        rcases Nat.lt_or_eq_of_le hjle with hjlt | hjeq
        · exact hidx.2.2 j hj1 (by omega)
        · rw [hjeq]
          exact hInelig
    · have hge : eligible.val.length ≤ idx.val := by
        simp only [UScalar.lt_equiv, not_lt] at hcmp
        simpa only [Slice.len_val] using hcmp
      refine ⟨ControlFlow.done none, rfl, ?_⟩
      show ∀ j, index.val ≤ j → j < eligible.val.length → IneligibleAt eligible j
      intro j hj1 hj2
      exact hidx.2.2 j hj1 (by omega)
  · exact ⟨le_rfl, hinv, fun j hj1 hj2 => absurd hj1 (Nat.not_le_of_lt hj2)⟩

/-- A `none` result from the scan forces every position from `index` through the
length to be false. -/
theorem first_eligible_loop_none_spec (eligible : Slice Bool) (index : Std.Usize)
    (hinv : index.val ≤ eligible.val.length)
    (h : deployment.first_eligible_loop eligible index = ok none) :
    ∀ j, index.val ≤ j → j < eligible.val.length → IneligibleAt eligible j := by
  obtain ⟨r, hr, hpost⟩ := WP.spec_imp_exists (first_eligible_loop_core eligible index hinv)
  rw [h] at hr
  cases r with
  | none => exact hpost
  | some j => exact absurd hr (by simp)

/-- Every position from `index` through the length false forces the `none`
result — the converse half of `first_eligible_loop_none_spec`. -/
theorem first_eligible_loop_none_of (eligible : Slice Bool) (index : Std.Usize)
    (hinv : index.val ≤ eligible.val.length)
    (h : ∀ j, index.val ≤ j → j < eligible.val.length → IneligibleAt eligible j) :
    deployment.first_eligible_loop eligible index = ok none := by
  obtain ⟨r, hr, hpost⟩ := WP.spec_imp_exists (first_eligible_loop_core eligible index hinv)
  cases r with
  | none => exact hr
  | some j =>
    have hpost' : index.val ≤ j.val ∧ EligibleAt eligible j.val ∧
        ∀ k, index.val ≤ k → k < j.val → IneligibleAt eligible k := hpost
    have hInelig := h j.val hpost'.1 (EligibleAt.in_bounds hpost'.2.1).1
    exact (not_eligible_ineligible hpost'.2.1 hInelig).elim

/-- A `some i` result from the scan is the first eligible position at or after
`index`. -/
theorem first_eligible_loop_some_spec (eligible : Slice Bool) (index : Std.Usize)
    (hinv : index.val ≤ eligible.val.length) (i : Std.Usize)
    (h : deployment.first_eligible_loop eligible index = ok (some i)) :
    index.val ≤ i.val ∧ EligibleAt eligible i.val ∧
      ∀ j, index.val ≤ j → j < i.val → IneligibleAt eligible j := by
  obtain ⟨r, hr, hpost⟩ := WP.spec_imp_exists (first_eligible_loop_core eligible index hinv)
  rw [h] at hr
  cases r with
  | none => exact absurd hr (by simp)
  | some j =>
    have hij : i = j := by simpa using hr
    subst hij
    simpa using hpost

/-- `first_eligible` returns `some i` only for the first eligible position. -/
theorem first_eligible_spec (eligible : Slice Bool) (i : Std.Usize)
    (h : deployment.first_eligible eligible = ok (some i)) :
    EligibleAt eligible i.val ∧ ∀ j, j < i.val → IneligibleAt eligible j := by
  have hloop := first_eligible_loop_some_spec eligible 0#usize (Nat.zero_le _) i
    (by simpa only [deployment.first_eligible] using h)
  exact ⟨hloop.2.1, fun j hj => hloop.2.2 j (Nat.zero_le _) hj⟩

/-- `first_eligible` returns `none` exactly when no position is eligible — the
empty vector and the all-false vector are the two total cases. -/
theorem first_eligible_none_iff (eligible : Slice Bool) :
    deployment.first_eligible eligible = ok none ↔
      ∀ j, j < eligible.val.length → IneligibleAt eligible j := by
  constructor
  · intro h
    have hloop := first_eligible_loop_none_spec eligible 0#usize (Nat.zero_le _) h
    exact fun j hj => hloop j (Nat.zero_le _) hj
  · intro h
    have hloop := first_eligible_loop_none_of eligible 0#usize (Nat.zero_le _)
      (fun j _ hj => h j hj)
    simpa only [deployment.first_eligible] using hloop

/-- Concrete all-false eligibility vector for the checked witness. -/
def witnessNoEligible : Slice Bool :=
  Slice.from [false, false] (by scalar_tac)

/-- Closed witness for the `none` direction: over a concrete two-position
all-false vector the scan exhausts and returns `None`, so the `none`
characterisation is discharged on a closed term and not only as an implication. -/
theorem first_eligible_none_checked_witness :
    deployment.first_eligible witnessNoEligible = ok none := by
  have hall : ∀ j, (0#usize).val ≤ j → j < witnessNoEligible.val.length →
      IneligibleAt witnessNoEligible j := by
    intro j _ hj2
    have hj2' : j = 0 ∨ j = 1 := by
      simp [witnessNoEligible, Slice.from_val] at hj2 ⊢
      omega
    rcases hj2' with rfl | rfl
    · simp [IneligibleAt, witnessNoEligible, Slice.from_val]
    · simp [IneligibleAt, witnessNoEligible, Slice.from_val]
  simpa only [deployment.first_eligible] using
    (first_eligible_loop_none_of witnessNoEligible 0#usize (Nat.zero_le _) hall)

end IntentEvaluation
