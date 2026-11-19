import IntentProofs.Extract
import Mathlib.Tactic.IntervalCases

open Aeneas Aeneas.Std Result

namespace IntentCores

set_option maxHeartbeats 1000000

local macro_rules
| `(tactic| get_elem_tactic) => `(tactic| grind)

/-! ## W15-T2 — `edit_budget` (cores::schedule) -/

/-- The clamp always lands inside the configured band `[b_min, b_max]`. -/
theorem clamp_budget_band (raw b_min b_max : Std.I64) (h : b_min ≤ b_max) :
    ∃ v, cores.schedule.clamp_budget raw b_min b_max = ok v ∧ b_min ≤ v ∧ v ≤ b_max := by
  unfold cores.schedule.clamp_budget
  split
  · exact ⟨b_min, rfl, le_rfl, h⟩
  · split
    · exact ⟨b_max, rfl, h, le_rfl⟩
    · exact ⟨raw, rfl, le_of_not_gt (by assumption), le_of_not_gt (by assumption)⟩

/-- Clamping is monotone in the raw value. (The caller's budget table is tested at
the encoding boundary — `budget_table` in `telos-core/src/schedule.rs`;
the table shape is NOT proved here.) -/
theorem clamp_budget_mono (raw1 raw2 b_min b_max : Std.I64) (hband : b_min ≤ b_max)
    (h : raw1 ≤ raw2)
    {v1 v2 : Std.I64}
    (h1 : cores.schedule.clamp_budget raw1 b_min b_max = ok v1)
    (h2 : cores.schedule.clamp_budget raw2 b_min b_max = ok v2) :
    v1 ≤ v2 := by
  simp only [cores.schedule.clamp_budget] at h1 h2
  split_ifs at h1 h2 <;> simp_all <;> omega

/-- Clamp identity at the band endpoints: `b_max` stays `b_max`, `b_min` stays `b_min`. -/
theorem clamp_budget_endpoints (b_min b_max : Std.I64) (h : b_min ≤ b_max) :
    cores.schedule.clamp_budget b_max b_min b_max = ok b_max
      ∧ cores.schedule.clamp_budget b_min b_min b_max = ok b_min := by
  simp only [cores.schedule.clamp_budget]
  constructor <;> split_ifs <;> simp_all <;> omega

/-! ## W15-T5 — `prune_set` / stall (cores::history) -/

/-- `in_window` is monotone in the window: a record inside a narrow window is
    inside every wider one. -/
theorem in_window_mono (age n n' : Std.I64)
    (h : cores.history.in_window age n = ok true) (hn : n ≤ n') :
    cores.history.in_window age n' = ok true := by
  unfold cores.history.in_window at *
  simp only [ok.injEq] at h ⊢
  rw [decide_eq_true_eq] at h ⊢
  exact le_trans h hn

/-- The stall predicate: if the checked level difference succeeds as `i`, the flag
    is exactly `i ≤ delta`. -/
theorem stall_at_spec (prev cur delta i : Std.I64) (h : cur - prev = ok i) :
    cores.history.stall_at prev cur delta = ok (decide (i ≤ delta)) := by
  unfold cores.history.stall_at
  simp [h]

/-! ## W06 — `family_factor_table` (eval) -/

lemma clamp_upper_mono (raw1 raw2 max_bound : Std.U32) (h : raw1 ≤ raw2)
    {v1 v2 : Std.U32}
    (h1 : (if max_bound > 0#u32 then if raw1 > max_bound then ok max_bound else ok raw1 else ok raw1) = ok v1)
    (h2 : (if max_bound > 0#u32 then if raw2 > max_bound then ok max_bound else ok raw2 else ok raw2) = ok v2) :
    v1 ≤ v2 := by
  split_ifs at h1 h2
  all_goals (simp_all; try omega)

lemma fallback_gt_16 (m : Std.U32)
    (h0 : m = 0#u32 → False)
    (h1 : m = 1#u32 → False)
    (h2 : m = 2#u32 → False)
    (h3 : m = 3#u32 → False)
    (h4 : m = 4#u32 → False)
    (h5 : m = 5#u32 → False)
    (h6 : m = 6#u32 → False)
    (h7 : m = 7#u32 → False)
    (h8 : m = 8#u32 → False)
    (h9 : m = 9#u32 → False)
    (h10 : m = 10#u32 → False)
    (h11 : m = 11#u32 → False)
    (h12 : m = 12#u32 → False)
    (h13 : m = 13#u32 → False)
    (h14 : m = 14#u32 → False)
    (h15 : m = 15#u32 → False)
    (h16 : m = 16#u32 → False) :
    16 < m.val := by
  by_contra hle
  have : m.val ≤ 16 := by omega
  interval_cases hm : m.val
  · apply h0; apply UScalar.eq_of_val_eq; exact hm
  · apply h1; apply UScalar.eq_of_val_eq; exact hm
  · apply h2; apply UScalar.eq_of_val_eq; exact hm
  · apply h3; apply UScalar.eq_of_val_eq; exact hm
  · apply h4; apply UScalar.eq_of_val_eq; exact hm
  · apply h5; apply UScalar.eq_of_val_eq; exact hm
  · apply h6; apply UScalar.eq_of_val_eq; exact hm
  · apply h7; apply UScalar.eq_of_val_eq; exact hm
  · apply h8; apply UScalar.eq_of_val_eq; exact hm
  · apply h9; apply UScalar.eq_of_val_eq; exact hm
  · apply h10; apply UScalar.eq_of_val_eq; exact hm
  · apply h11; apply UScalar.eq_of_val_eq; exact hm
  · apply h12; apply UScalar.eq_of_val_eq; exact hm
  · apply h13; apply UScalar.eq_of_val_eq; exact hm
  · apply h14; apply UScalar.eq_of_val_eq; exact hm
  · apply h15; apply UScalar.eq_of_val_eq; exact hm
  · apply h16; apply UScalar.eq_of_val_eq; exact hm

lemma family_factor_table_cases (m max_bound : Std.U32) :
    ∃ raw : Std.U32, eval.family_factor_table m max_bound =
      (if max_bound > 0#u32 then if raw > max_bound then ok max_bound else ok raw else ok raw) ∧
      (m.val ≤ 1 ∧ raw = 1000#u32 ∨
       m.val = 2 ∧ raw = 1177#u32 ∨
       m.val = 3 ∧ raw = 1482#u32 ∨
       m.val = 4 ∧ raw = 1665#u32 ∨
       m.val = 5 ∧ raw = 1794#u32 ∨
       m.val = 6 ∧ raw = 1893#u32 ∨
       m.val = 7 ∧ raw = 1973#u32 ∨
       m.val = 8 ∧ raw = 2039#u32 ∨
       m.val = 9 ∧ raw = 2096#u32 ∨
       m.val = 10 ∧ raw = 2146#u32 ∨
       m.val = 11 ∧ raw = 2189#u32 ∨
       m.val = 12 ∧ raw = 2228#u32 ∨
       m.val = 13 ∧ raw = 2263#u32 ∨
       m.val = 14 ∧ raw = 2296#u32 ∨
       m.val = 15 ∧ raw = 2325#u32 ∨
       m.val = 16 ∧ raw = 2353#u32 ∨
       16 < m.val ∧ raw = 2400#u32) := by
  simp only [eval.family_factor_table]
  split
  all_goals (
    simp only [Bind.bind, bind_ok]
    first
    | (refine ⟨_, rfl, Or.inl ⟨by decide, rfl⟩⟩)
    | (refine ⟨_, rfl, Or.inr (Or.inl ⟨by decide, rfl⟩)⟩)
    | (refine ⟨_, rfl, Or.inr (Or.inr (Or.inl ⟨by decide, rfl⟩))⟩)
    | (refine ⟨_, rfl, Or.inr (Or.inr (Or.inr (Or.inl ⟨by decide, rfl⟩)))⟩)
    | (refine ⟨_, rfl, Or.inr (Or.inr (Or.inr (Or.inr (Or.inl ⟨by decide, rfl⟩))))⟩)
    | (refine ⟨_, rfl, Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl ⟨by decide, rfl⟩)))))⟩)
    | (refine ⟨_, rfl, Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl ⟨by decide, rfl⟩))))))⟩)
    | (refine ⟨_, rfl, Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl ⟨by decide, rfl⟩)))))))⟩)
    | (refine ⟨_, rfl, Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl ⟨by decide, rfl⟩))))))))⟩)
    | (refine ⟨_, rfl, Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl ⟨by decide, rfl⟩)))))))))⟩)
    | (refine ⟨_, rfl, Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl ⟨by decide, rfl⟩))))))))))⟩)
    | (refine ⟨_, rfl, Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl ⟨by decide, rfl⟩)))))))))))⟩)
    | (refine ⟨_, rfl, Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl ⟨by decide, rfl⟩))))))))))))⟩)
    | (refine ⟨_, rfl, Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl ⟨by decide, rfl⟩)))))))))))))⟩)
    | (refine ⟨_, rfl, Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl ⟨by decide, rfl⟩))))))))))))))⟩)
    | (refine ⟨_, rfl, Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl ⟨by decide, rfl⟩)))))))))))))))⟩)
    | (
      rename_i h0 h1 h2 h3 h4 h5 h6 h7 h8 h9 h10 h11 h12 h13 h14 h15 h16
      have hgt := fallback_gt_16 m h0 h1 h2 h3 h4 h5 h6 h7 h8 h9 h10 h11 h12 h13 h14 h15 h16
      refine ⟨_, rfl, ?_⟩
      iterate 16 apply Or.inr
      exact ⟨hgt, rfl⟩
    )
  )

/-- Result stays within the configured band `[1000, max_bound]`. -/
theorem family_factor_table_band (m max_bound : Std.U32) (h : 1000#u32 ≤ max_bound) :
    ∃ v, eval.family_factor_table m max_bound = ok v ∧ 1000#u32 ≤ v ∧ v ≤ max_bound := by
  simp only [eval.family_factor_table]
  have hmb : 1000 ≤ max_bound.val := h
  split
  all_goals (
    simp only [Bind.bind, bind_ok]
    split_ifs with h1 h2
    · exact ⟨max_bound, rfl, h, le_rfl⟩
    · exact ⟨_, rfl, by decide, le_of_not_gt (by assumption)⟩
    · have : ¬(0 < max_bound.val) := by assumption
      omega
  )

/-- For `m <= 1`, the factor is unit (1000‰). -/
theorem family_factor_table_unit (m max_bound : Std.U32) (hm : m ≤ 1#u32) (h : 1000#u32 ≤ max_bound) :
    eval.family_factor_table m max_bound = ok 1000#u32 := by
  simp only [eval.family_factor_table]
  have hmb : 1000 ≤ max_bound.val := h
  have hmval : m.val ≤ 1 := hm
  split
  · -- case 0
    simp only [Bind.bind, bind_ok]
    split_ifs with h1 h2
    · have : max_bound.val < 1000 := h2; omega
    · rfl
    · have : ¬(0 < max_bound.val) := h1; omega
  · -- case 1
    simp only [Bind.bind, bind_ok]
    split_ifs with h1 h2
    · have : max_bound.val < 1000 := h2; omega
    · rfl
    · have : ¬(0 < max_bound.val) := h1; omega
  · change 2 ≤ 1 at hmval; omega
  · change 3 ≤ 1 at hmval; omega
  · change 4 ≤ 1 at hmval; omega
  · change 5 ≤ 1 at hmval; omega
  · change 6 ≤ 1 at hmval; omega
  · change 7 ≤ 1 at hmval; omega
  · change 8 ≤ 1 at hmval; omega
  · change 9 ≤ 1 at hmval; omega
  · change 10 ≤ 1 at hmval; omega
  · change 11 ≤ 1 at hmval; omega
  · change 12 ≤ 1 at hmval; omega
  · change 13 ≤ 1 at hmval; omega
  · change 14 ≤ 1 at hmval; omega
  · change 15 ≤ 1 at hmval; omega
  · change 16 ≤ 1 at hmval; omega
  · rename_i h0 h1 _ _ _ _ _ _ _ _ _ _ _ _ _ _ _
    exfalso
    have : m.val = 0 ∨ m.val = 1 := by omega
    rcases this with hz | ho
    · apply h0; apply UScalar.eq_of_val_eq; exact hz
    · apply h1; apply UScalar.eq_of_val_eq; exact ho

/-- The family factor table is monotonically non-decreasing in `m`. -/
theorem family_factor_table_mono (m1 m2 max_bound : Std.U32) (h : m1 ≤ m2)
    {v1 v2 : Std.U32}
    (h1 : eval.family_factor_table m1 max_bound = ok v1)
    (h2 : eval.family_factor_table m2 max_bound = ok v2) :
    v1 ≤ v2 := by
  obtain ⟨raw1, hstep1, hval1⟩ := family_factor_table_cases m1 max_bound
  obtain ⟨raw2, hstep2, hval2⟩ := family_factor_table_cases m2 max_bound
  rw [hstep1] at h1
  rw [hstep2] at h2
  apply clamp_upper_mono raw1 raw2 max_bound _ h1 h2
  have hm : m1.val ≤ m2.val := h
  rcases hval1 with ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩
  all_goals (
    rcases hval2 with ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩ | ⟨_, rfl⟩
    all_goals (
      first
      | decide
      | (exfalso; omega)
    )
  )

/-! ## W10 — `stale_ratio_permille` (memory::hygiene) -/

/-- Specification of Rust's `core::num::<u64>::saturating_mul`:
    computes `x * y` saturating at `u64::MAX`. -/
axiom core_num_U64_saturating_mul_spec (x y : Std.U64) :
  ∃ z : Std.U64, core.num.U64.saturating_mul x y = ok z ∧ z.val = min (x.val * y.val) Std.U64.max

/-- A zero live count has ratio 0. -/
theorem stale_ratio_permille_zero (stale : Std.U64) :
    memory.hygiene.stale_ratio_permille stale 0#u64 = ok 0#u32 := by
  unfold memory.hygiene.stale_ratio_permille
  rfl

/-- When stale ≤ live, the ratio is bounded by 1000‰ (100%). -/
theorem stale_ratio_permille_le (stale live : Std.U64)
    (h : stale ≤ live)
    {v : Std.U32}
    (hv : memory.hygiene.stale_ratio_permille stale live = ok v) :
    v ≤ 1000#u32 := by
  unfold memory.hygiene.stale_ratio_permille at hv
  by_cases hlive : live = 0#u64
  · rw [if_pos hlive] at hv
    simp only [ok.injEq] at hv
    subst hv
    decide
  · rw [if_neg hlive] at hv
    simp only [Bind.bind] at hv
    obtain ⟨prod, hprod, hprod_val⟩ := core_num_U64_saturating_mul_spec stale 1000#u64
    rw [hprod] at hv
    simp only [bind_ok] at hv
    have hlive_nz : live.val ≠ 0 := by
      intro hz
      apply hlive
      apply UScalar.eq_of_val_eq
      exact hz
    obtain ⟨quot, hdiv, hdiv_val⟩ := UScalar.div_spec prod hlive_nz
    rw [hdiv] at hv
    simp only [bind_ok] at hv
    simp only [ok.injEq] at hv
    subst hv
    have h1000_val : (1000#u64 : Std.U64).val = 1000 := by rfl
    have hprod_le : prod.val ≤ live.val * 1000 := by
      have h1 : prod.val ≤ stale.val * (1000#u64 : Std.U64).val := by
        rw [hprod_val]
        exact Nat.min_le_left (stale.val * (1000#u64 : Std.U64).val) Std.U64.max
      have h2 : stale.val ≤ live.val := h
      rw [h1000_val] at h1
      nlinarith
    have hquot_le : quot.val ≤ 1000 := by
      rw [hdiv_val]
      have : prod.val / live.val ≤ live.val * 1000 / live.val := by
        apply Nat.div_le_div_right hprod_le
      have : live.val * 1000 / live.val = 1000 := by
        exact Nat.mul_div_cancel_left 1000 (by omega)
      omega
    have hcast : (UScalar.cast .U32 quot).val = quot.val := by
      apply UScalar.cast_val_mod_pow_of_inBounds_eq
      have : (UScalarTy.U32).numBits = 32 := by rfl
      rw [this]
      show quot.val < 2^32
      omega
    show (UScalar.cast .U32 quot).val ≤ (1000#u32 : Std.U32).val
    rw [hcast]
    have : (1000#u32 : Std.U32).val = 1000 := by rfl
    rw [this]
    exact hquot_le

end IntentCores
