import IntentProofs.Extract

/-! # W15b-T2 — `novelty_count` (cores::components)

The extracted core counts the edits `j < n` that are (a) structural, (b) have
incumbent count zero, and (c) the **first occurrence** of their id (the dedup scan;
see `telos-core/src/cores/components.rs`).  This file defines the counting
model (`counted`, `countUpTo`) and proves, against the frozen artifact
`IntentProofs/Extract.lean`:

* `novelty_count_spec`        — the exact model value (loop invariants over
  `Aeneas.Std.loop.spec_decr_nat` for both the outer scan and the dedup scan);
* `novelty_count_nonneg`      — `0 ≤ ν`;
* `novelty_count_le_len`      — `ν ≤ n` (fails on an overcounting mutant such as
  `total += 2`);
* `novelty_count_le_distinct` — `ν ≤ |{distinct ids among the first n edits}|
  (fails on the dedup-removal mutant).

Precondition: the scan length `n = min(len ids, len counts, len structural)` is at
most `i64::MAX`, so the `total += 1` counter cannot overflow (stated explicitly in
each theorem; the counter is `i64`). -/

open Aeneas Aeneas.Std Result

namespace IntentCores

set_option maxHeartbeats 1000000

namespace Novelty

/-! ### The counting model (hand-written; the loop invariants step against it) -/

/-- `firstAt ids j` — the id at position `j` does not occur at any earlier position. -/
def firstAt (ids : List Std.I64) (j : Nat) : Prop :=
  ∀ k < j, ids[k]? ≠ ids[j]?

/-- An edit is *counted* iff it is structural, its incumbent count is zero, and it
is the first occurrence of its id. -/
def counted (ids counts : List Std.I64) (structural : List Bool) (j : Nat) : Prop :=
  structural[j]? = some true ∧ counts[j]? = some 0#i64 ∧ firstAt ids j

instance decFirstAt (ids : List Std.I64) (j : Nat) : Decidable (firstAt ids j) := by
  unfold firstAt; infer_instance

instance decCounted (ids counts : List Std.I64) (structural : List Bool) (j : Nat) :
    Decidable (counted ids counts structural j) := by
  unfold counted; infer_instance

/-- Number of positions `< i` satisfying `Q`. Recursive so that the loop-invariant
step is `rfl`. -/
def countUpTo (Q : Nat → Prop) [inst : ∀ j, Decidable (Q j)] : Nat → Nat
  | 0 => 0
  | i + 1 => countUpTo Q i + if Q i then 1 else 0

theorem countUpTo_succ (Q : Nat → Prop) [inst : ∀ j, Decidable (Q j)] (i : Nat) :
    countUpTo Q (i + 1) = countUpTo Q i + if Q i then 1 else 0 := rfl

/-- The model value `ν`: counted edits among the first `i` positions. -/
def novCount (ids counts : List Std.I64) (structural : List Bool) (i : Nat) : Nat :=
  countUpTo (counted ids counts structural) i

/-- The number of edits the core scans: the shortest of the three slices. -/
def scanN (ids counts : List Std.I64) (structural : List Bool) : Nat :=
  min (min ids.length counts.length) structural.length

theorem countUpTo_le (Q : Nat → Prop) [inst : ∀ j, Decidable (Q j)] (i : Nat) :
    countUpTo Q i ≤ i := by
  induction i with
  | zero => rfl
  | succ i ih => rw [countUpTo]; split_ifs <;> omega

theorem countUpTo_mono {Q Q' : Nat → Prop} [instQ : ∀ j, Decidable (Q j)]
    [instQ' : ∀ j, Decidable (Q' j)] {i : Nat} (h : ∀ j < i, Q j → Q' j) :
    countUpTo Q i ≤ countUpTo Q' i := by
  induction i with
  | zero => rfl
  | succ i ih =>
    have h' : ∀ j < i, Q j → Q' j := fun j hj => h j (Nat.lt_succ_of_lt hj)
    have hi : Q i → Q' i := h i (Nat.lt_succ_self i)
    have hih := ih h'
    rw [countUpTo, countUpTo]
    by_cases hQi : Q i <;> by_cases hQi' : Q' i <;> simp [hQi, hQi'] <;>
      first | omega | exact absurd (hi hQi) hQi'

/-- The first-occurrence scan counts each id once: exactly the number of distinct
ids among the first `i` edits. -/
theorem countUpTo_firstAt_eq_distinct (ids : List Std.I64) (i : Nat) (hi : i ≤ ids.length) :
    countUpTo (firstAt ids) i = ((ids.take i).map (fun x => x.val)).toFinset.card := by
  have hg : ∀ k (hk : k < ids.length), (ids.getD k 0#i64).val = (ids[k]'hk).val := fun k hk =>
    by rw [List.getD_eq_getElem ids 0#i64 hk]
  have main : ∀ m, m ≤ i →
      ((List.range m).map (fun k => (ids.getD k 0#i64).val)).toFinset.card
        = countUpTo (firstAt ids) m := by
    intro m
    induction m with
    | zero => intro; rfl
    | succ m ih =>
      intro hm
      have hm' : m < i := Nat.lt_of_succ_le hm
      have hklen : m < ids.length := lt_of_lt_of_le hm' hi
      have hrange : (List.range (m + 1)).map (fun k => (ids.getD k 0#i64).val)
          = ((List.range m).map (fun k => (ids.getD k 0#i64).val))
              ++ [(ids.getD m 0#i64).val] := by
        rw [List.range_succ, List.map_append]
        rfl
      have hfirst : firstAt ids m ↔ (ids.getD m 0#i64).val
          ∉ ((List.range m).map (fun k => (ids.getD k 0#i64).val)).toFinset := by
        constructor
        · intro h mem
          simp only [List.mem_toFinset, List.mem_map, List.mem_range] at mem
          obtain ⟨k, hk, hkval⟩ := mem
          have hklen' : k < ids.length := by omega
          have hne := h k hk
          simp only [List.getElem?_eq_getElem hklen',
            List.getElem?_eq_getElem hklen, Option.some.injEq] at hne
          rw [hg k hklen', hg m hklen] at hkval
          exact hne (congrArg some (IScalar.eq_imp _ _ hkval))
        · intro hmem k hk
          have hklen' : k < ids.length := by omega
          intro hopt
          simp only [List.getElem?_eq_getElem hklen',
            List.getElem?_eq_getElem hklen, Option.some.injEq] at hopt
          apply hmem
          simp only [List.mem_toFinset, List.mem_map, List.mem_range]
          refine ⟨k, hk, ?_⟩
          rw [hg k hklen', hg m hklen]
          exact congrArg (fun x : Std.I64 => x.val) hopt
      have hts : ∀ (l : List Int) (x : Int), (l ++ [x]).toFinset = insert x l.toFinset := by
        intro l x; simp [List.toFinset_append, List.toFinset_cons]
      rw [hrange, hts, Finset.card_insert_eq_ite, ih (Nat.le_of_lt hm'), countUpTo_succ]
      by_cases hfa : firstAt ids m
      · have hnotin : (ids.getD m 0#i64).val
            ∉ ((List.range m).map (fun k => (ids.getD k 0#i64).val)).toFinset := hfirst.mp hfa
        rw [if_neg hnotin, if_pos hfa]
      · have hin : (ids.getD m 0#i64).val
            ∈ ((List.range m).map (fun k => (ids.getD k 0#i64).val)).toFinset := by
          by_contra h
          exact hfa (hfirst.mpr h)
        rw [if_pos hin, if_neg hfa]
        omega
  have hbridge : ((ids.take i).map (fun x => x.val))
      = ((List.range i).map (fun k => (ids.getD k 0#i64).val)) := by
    apply List.ext_getElem
    · rw [List.length_map, List.length_take, List.length_map, List.length_range]
      exact min_eq_left hi
    · intro k h1 h2
      have hk1 : k < (ids.take i).length := by rw [List.length_map] at h1; exact h1
      have hk : k < ids.length := by
        have := hk1
        rw [List.length_take] at this
        rw [min_eq_left hi] at this
        exact lt_of_lt_of_le this hi
      have hk2 : k < (List.range i).length := by rw [List.length_map] at h2; exact h2
      simp only [List.getElem_map, List.getElem_take, List.getElem_range,
        List.getD_eq_getElem ids 0#i64 hk, hk1, hk2]
  rw [hbridge]
  exact (main i le_rfl).symm

theorem novCount_le (ids counts : List Std.I64) (structural : List Bool) (i : Nat) :
    novCount ids counts structural i ≤ i :=
  countUpTo_le (counted ids counts structural) i

end Novelty

open Novelty

/-! ### Evaluation helpers on the frozen artifact -/

/-- An in-bounds slice read succeeds with the list element (frozen artifact
`Slice.index_usize`). -/
theorem slice_index_eq {α} (v : Slice α) (k : Std.Usize) (hk : k.val < v.val.length) :
    Slice.index_usize v k = ok v.val[k.val] := by
  simp only [Slice.index_usize, Slice.getElem?_Usize_eq,
    List.getElem?_eq_getElem hk]

/-- Checked `usize` addition (frozen artifact `+`): succeeds exactly below `Usize.max`. -/
theorem usize_add_eq (x y : Std.Usize) (h : x.val + y.val ≤ Usize.max) :
    ∃ z, x + y = ok z ∧ z.val = x.val + y.val := by
  obtain ⟨z, hz, hzval⟩ := WP.spec_imp_exists
    (Usize.add_spec (x := x) (y := y) (by simpa using h))
  exact ⟨z, hz, by simpa using hzval⟩

/-- Checked `i64` addition (frozen artifact `+`): succeeds inside the `i64` band. -/
theorem i64_add_eq (x y : Std.I64) (hmin : I64.min ≤ x.val + y.val)
    (hmax : x.val + y.val ≤ I64.max) :
    ∃ z, x + y = ok z ∧ z.val = x.val + y.val := by
  obtain ⟨z, hz, hzval⟩ := WP.spec_imp_exists
    (I64.add_spec (x := x) (y := y) (by simpa using hmin) (by simpa using hmax))
  exact ⟨z, hz, by simpa using hzval⟩

/-! ### The dedup scan (inner loop) -/

theorem novelty_inner_spec (ids : Slice Std.I64) (i j : Std.Usize) (first : Bool)
    (hj : j.val ≤ i.val) (hi : i.val < ids.val.length) :
    ∃ b, cores.components.novelty_count_loop0_loop0 ids i first j = ok b ∧
      (b = true ↔ (first = true ∧ ∀ k, j.val ≤ k → k < i.val →
        ids.val[k]? ≠ ids.val[i.val]?)) := by
  have h := loop.spec_decr_nat
    (measure := fun s : Bool × Std.Usize => i.val - s.2.val)
    (inv := fun s : Bool × Std.Usize => (j.val ≤ s.2.val ∧ s.2.val ≤ i.val ∧
      (s.1 = true ↔ (first = true ∧ ∀ k, j.val ≤ k → k < s.2.val →
        ids.val[k]? ≠ ids.val[i.val]?))))
    (post := fun b => (b = true ↔ (first = true ∧ ∀ k, j.val ≤ k → k < i.val →
      ids.val[k]? ≠ ids.val[i.val]?)))
    (body := fun s : Bool × Std.Usize =>
      cores.components.novelty_count_loop0_loop0.body ids i s.1 s.2)
    (x := (first, j))
    (hBody := by
      rintro ⟨first', j'⟩ hst
      change j.val ≤ j'.val ∧ j'.val ≤ i.val ∧
        (first' = true ↔ (first = true ∧ ∀ k, j.val ≤ k → k < j'.val →
          ids.val[k]? ≠ ids.val[i.val]?)) at hst
      rcases hst with ⟨hle, hle2, hiff⟩
      rw [WP.spec_equiv_exists]
      simp only [cores.components.novelty_count_loop0_loop0.body]
      split_ifs with hcmp
      · -- One more scan step.
        have hcmp' : j'.val < i.val := by simpa using hcmp
        have hj' : j'.val < ids.val.length := by omega
        rw [slice_index_eq ids j' hj', slice_index_eq ids i hi]
        simp only [Bind.bind, bind_ok]
        obtain ⟨zj, hzj, hzjval'⟩ := usize_add_eq j' 1#usize (by
          have hlen := Slice.property ids
          have hone : (1#usize).val = 1 := by simp
          omega)
        have hzjval : zj.val = j'.val + 1 := by simpa using hzjval'
        have hjv : ids.val[j'.val]? = some ids.val[j'.val] := List.getElem?_eq_getElem hj'
        have hiv : ids.val[i.val]? = some ids.val[i.val] := List.getElem?_eq_getElem hi
        by_cases heq : ids.val[j'.val] = ids.val[i.val]
        · have hfirst : (if ids.val[j'.val] = ids.val[i.val] then ok false else ok first')
              = (ok false : Result Bool) := by simp [heq]
          rw [hfirst, hzj]; simp only [Bind.bind, bind_ok]
          refine ⟨ControlFlow.cont (false, zj), rfl, ?_⟩
          show (j.val ≤ zj.val ∧ zj.val ≤ i.val ∧
            (false = true ↔ (first = true ∧ ∀ k, j.val ≤ k → k < zj.val →
              ids.val[k]? ≠ ids.val[i.val]?))) ∧ i.val - zj.val < i.val - j'.val
          constructor
          · refine ⟨?_, ?_, ?_⟩
            · omega
            · omega
            · constructor <;> intro hcon
              · simp at hcon
              · obtain ⟨_, hall⟩ := hcon
                have := hall j' (by omega) (by omega)
                simp [hjv, hiv, heq] at this
          · omega
        · have hfirst : (if ids.val[j'.val] = ids.val[i.val] then ok false else ok first')
              = (ok first' : Result Bool) := by simp [heq]
          rw [hfirst, hzj]; simp only [Bind.bind, bind_ok]
          refine ⟨ControlFlow.cont (first', zj), rfl, ?_⟩
          show (j.val ≤ zj.val ∧ zj.val ≤ i.val ∧
            (first' = true ↔ (first = true ∧ ∀ k, j.val ≤ k → k < zj.val →
              ids.val[k]? ≠ ids.val[i.val]?))) ∧ i.val - zj.val < i.val - j'.val
          constructor
          · refine ⟨?_, ?_, ?_⟩
            · omega
            · omega
            · constructor
              · intro h'
                rw [hiff] at h'
                obtain ⟨h1, h2⟩ := h'
                refine ⟨h1, ?_⟩
                intro k hk1 hk2
                by_cases hk : k = j'.val
                · subst hk; simp [hjv, hiv, heq]
                · exact h2 k hk1 (by omega)
              · intro h'
                obtain ⟨h1, h2⟩ := h'
                rw [hiff]
                exact ⟨h1, fun k hk1 hk2 => h2 k hk1 (by omega)⟩
          · omega
      · -- Exit: `j' = i`, so the scan so far is the whole scan.
        have hcmp' : ¬ j'.val < i.val := by simpa using hcmp
        refine ⟨ControlFlow.done first', rfl, ?_⟩
        have hj' : j'.val = i.val := by omega
        rw [hj'] at hiff
        exact hiff)
    (hInv := by
      change j.val ≤ j.val ∧ j.val ≤ i.val ∧
        (first = true ↔ (first = true ∧ ∀ k, j.val ≤ k → k < j.val →
          ids.val[k]? ≠ ids.val[i.val]?))
      refine ⟨le_rfl, hj, ?_⟩
      constructor
      · intro h'; exact ⟨h', fun k _ hk2 => absurd hk2 (by omega)⟩
      · intro h'; exact h'.1)
  exact WP.spec_imp_exists h

/-! ### The outer scan (loop 0) -/

theorem novelty_outer_spec (ids counts : Slice Std.I64) (structural : Slice Bool)
    (n : Std.Usize) (total : Std.I64) (i : Std.Usize)
    (hnids : n.val ≤ ids.val.length) (hncounts : n.val ≤ counts.val.length)
    (hnstruct : n.val ≤ structural.val.length) (hi : i.val ≤ n.val)
    (hmax : (n.val : Int) ≤ I64.max)
    (htotal : total.val =
      (countUpTo (counted ids.val counts.val structural.val) i.val : Int)) :
    ∃ t, cores.components.novelty_count_loop0 ids counts structural n total i = ok t ∧
      t.val = (countUpTo (counted ids.val counts.val structural.val) n.val : Int) := by
  have h := loop.spec_decr_nat
    (measure := fun s : Std.I64 × Std.Usize => n.val - s.2.val)
    (inv := fun s : Std.I64 × Std.Usize =>
      (s.2.val ≤ n.val ∧
        s.1.val = (countUpTo (counted ids.val counts.val structural.val) s.2.val : Int)))
    (post := fun t =>
      t.val = (countUpTo (counted ids.val counts.val structural.val) n.val : Int))
    (body := fun s : Std.I64 × Std.Usize =>
      cores.components.novelty_count_loop0.body ids counts structural n s.1 s.2)
    (x := (total, i))
    (hBody := by
      rintro ⟨total1, i1⟩ hst
      change i1.val ≤ n.val ∧
        total1.val = (countUpTo (counted ids.val counts.val structural.val) i1.val : Int) at hst
      rcases hst with ⟨hle, hcount⟩
      have hnonneg : 0 ≤ total1.val := by
        have := countUpTo_le (counted ids.val counts.val structural.val) i1.val
        omega
      have hbound : total1.val ≤ (i1.val : Int) := by
        have := countUpTo_le (counted ids.val counts.val structural.val) i1.val
        omega
      rw [WP.spec_equiv_exists]
      simp only [cores.components.novelty_count_loop0.body]
      split_ifs with hcmp
      · have hcmp' : i1.val < n.val := by simpa using hcmp
        have hstruct : i1.val < structural.val.length := by omega
        rw [slice_index_eq structural i1 hstruct]
        simp only [Bind.bind, bind_ok]
        have hstructget : structural.val[i1.val]? = some structural.val[i1.val] :=
          List.getElem?_eq_getElem hstruct
        by_cases hbool : structural.val[i1.val] = true
        · rw [if_pos hbool]
          have hcounts : i1.val < counts.val.length := by omega
          rw [slice_index_eq counts i1 hcounts]
          simp only [Bind.bind, bind_ok]
          have hcountsget : counts.val[i1.val]? = some counts.val[i1.val] :=
            List.getElem?_eq_getElem hcounts
          by_cases hzero : counts.val[i1.val] = 0#i64
          · rw [if_pos hzero]
            have hi2 : i1.val < ids.val.length := by omega
            obtain ⟨b, hb, hbiff⟩ := novelty_inner_spec ids i1 0#usize true (by simp) hi2
            have hfirstAt : b = true ↔ firstAt ids.val i1.val := by
              constructor
              · intro h k hk
                exact (hbiff.mp h).2 k (by simp) hk
              · intro h
                refine hbiff.mpr ⟨rfl, ?_⟩
                intro k _ hk2
                exact h k hk2
            rw [hb]
            simp only [Bind.bind, bind_ok]
            by_cases hfirst : b = true
            · rw [if_pos hfirst]
              have hmin : I64.min ≤ total1.val + 1 := by
                have hmin0 : I64.min ≤ (0 : Int) := by simp [I64.min_eq]
                omega
              have hmax' : total1.val + 1 ≤ I64.max := by omega
              obtain ⟨z, hz, hzval⟩ := i64_add_eq total1 1#i64
                (by simpa using hmin) (by simpa using hmax')
              rw [hz]; simp only [Bind.bind, bind_ok]
              have husize : i1.val + 1 ≤ Usize.max := by
                have hlen := Slice.property structural
                have hone' : (1#usize).val = 1 := by simp
                omega
              obtain ⟨zi, hzi, hzival⟩ := usize_add_eq i1 1#usize (by simpa using husize)
              rw [hzi]; simp only [Bind.bind, bind_ok]
              refine ⟨ControlFlow.cont (z, zi), rfl, ?_⟩
              show (zi.val ≤ n.val ∧
                z.val = (countUpTo (counted ids.val counts.val structural.val) zi.val : Int))
                ∧ n.val - zi.val < n.val - i1.val
              have hcounted : counted ids.val counts.val structural.val i1.val := by
                refine ⟨?_, ?_, ?_⟩
                · simpa [hstructget] using hbool
                · simpa [hcountsget] using hzero
                · exact hfirstAt.mp hfirst
              have hzval' : z.val = total1.val + 1 := by simpa using hzval
              have hzival' : zi.val = i1.val + 1 := by simpa using hzival
              refine ⟨⟨?_, ?_⟩, ?_⟩
              · omega
              · rw [hzival', countUpTo_succ, if_pos hcounted]; omega
              · omega
            · rw [if_neg hfirst]
              have husize : i1.val + 1 ≤ Usize.max := by
                have hlen := Slice.property structural
                have hone' : (1#usize).val = 1 := by simp
                omega
              obtain ⟨zi, hzi, hzival⟩ := usize_add_eq i1 1#usize (by simpa using husize)
              rw [hzi]; simp only [Bind.bind, bind_ok]
              refine ⟨ControlFlow.cont (total1, zi), rfl, ?_⟩
              show (zi.val ≤ n.val ∧
                total1.val = (countUpTo (counted ids.val counts.val structural.val) zi.val : Int))
                ∧ n.val - zi.val < n.val - i1.val
              have hncounted : ¬ counted ids.val counts.val structural.val i1.val :=
                fun hc => hfirst (hfirstAt.mpr hc.2.2)
              have hzival' : zi.val = i1.val + 1 := by simpa using hzival
              refine ⟨⟨?_, ?_⟩, ?_⟩
              · omega
              · rw [hzival', countUpTo_succ, if_neg hncounted]; omega
              · omega
          · rw [if_neg hzero]
            have husize : i1.val + 1 ≤ Usize.max := by
              have hlen := Slice.property structural
              have hone' : (1#usize).val = 1 := by simp
              omega
            obtain ⟨zi, hzi, hzival⟩ := usize_add_eq i1 1#usize (by simpa using husize)
            rw [hzi]; simp only [Bind.bind, bind_ok]
            refine ⟨ControlFlow.cont (total1, zi), rfl, ?_⟩
            show (zi.val ≤ n.val ∧
              total1.val = (countUpTo (counted ids.val counts.val structural.val) zi.val : Int))
              ∧ n.val - zi.val < n.val - i1.val
            have hncounted : ¬ counted ids.val counts.val structural.val i1.val :=
              fun hc => hzero (by simpa [hcountsget] using hc.2.1)
            have hzival' : zi.val = i1.val + 1 := by simpa using hzival
            refine ⟨⟨?_, ?_⟩, ?_⟩
            · omega
            · rw [hzival', countUpTo_succ, if_neg hncounted]; omega
            · omega
        · rw [if_neg hbool]
          have husize : i1.val + 1 ≤ Usize.max := by
            have hlen := Slice.property structural
            have hone' : (1#usize).val = 1 := by simp
            omega
          obtain ⟨zi, hzi, hzival⟩ := usize_add_eq i1 1#usize (by simpa using husize)
          rw [hzi]; simp only [Bind.bind, bind_ok]
          refine ⟨ControlFlow.cont (total1, zi), rfl, ?_⟩
          show (zi.val ≤ n.val ∧
            total1.val = (countUpTo (counted ids.val counts.val structural.val) zi.val : Int))
            ∧ n.val - zi.val < n.val - i1.val
          have hncounted : ¬ counted ids.val counts.val structural.val i1.val :=
            fun hc => hbool (by simpa [hstructget] using hc.1)
          have hzival' : zi.val = i1.val + 1 := by simpa using hzival
          refine ⟨⟨?_, ?_⟩, ?_⟩
          · omega
          · rw [hzival', countUpTo_succ, if_neg hncounted]; omega
          · omega
      · -- Exit: `i1 = n`, so the scan so far is the whole scan.
        have hcmp' : ¬ i1.val < n.val := by simpa using hcmp
        refine ⟨ControlFlow.done total1, rfl, ?_⟩
        have hi1 : i1.val = n.val := by omega
        rw [hi1] at hcount
        exact hcount)
    (hInv := by
      change i.val ≤ n.val ∧
        total.val = (countUpTo (counted ids.val counts.val structural.val) i.val : Int)
      exact ⟨hi, htotal⟩)
  exact WP.spec_imp_exists h

/-! ### The whole core -/

/-- Common case analysis for the top-level scan-length computation. -/
theorem novelty_top (ids : Slice Std.I64) (counts : Slice Std.I64) (structural : Slice Bool)
    (n1 : Std.Usize) (hmax : (scanN ids.val counts.val structural.val : Int) ≤ I64.max)
    (hscan : n1.val = scanN ids.val counts.val structural.val) :
    ∃ ν, cores.components.novelty_count_loop0 ids counts structural n1 0#i64 0#usize = ok ν ∧
      ν.val = (novCount ids.val counts.val structural.val
        (scanN ids.val counts.val structural.val) : Int) := by
  have hnids : n1.val ≤ ids.val.length := by
    rw [hscan]; simp only [scanN]; omega
  have hncounts : n1.val ≤ counts.val.length := by
    rw [hscan]; simp only [scanN]; omega
  have hnstruct : n1.val ≤ structural.val.length := by
    rw [hscan]; simp only [scanN]; omega
  have hz : (0#usize).val = 0 := by simp
  have hzi : (0#i64).val = 0 := by simp
  obtain ⟨t, ht, htval⟩ := novelty_outer_spec ids counts structural n1 0#i64 0#usize
    hnids hncounts hnstruct (by omega) (by omega) (by
      rw [hzi, hz]
      show (0 : Int) = (countUpTo (counted ids.val counts.val structural.val) 0 : Int)
      simp [countUpTo])
  exact ⟨t, ht, by rw [htval, hscan]; exact rfl⟩

theorem novelty_count_spec (ids : Slice Std.I64) (counts : Slice Std.I64)
    (structural : Slice Bool)
    (hmax : (scanN ids.val counts.val structural.val : Int) ≤ I64.max) :
    ∃ ν, cores.components.novelty_count ids counts structural = ok ν ∧
      ν.val = (novCount ids.val counts.val structural.val
        (scanN ids.val counts.val structural.val) : Int) := by
  simp only [cores.components.novelty_count]
  by_cases hcmp1 : Slice.len ids < Slice.len counts
  · rw [if_pos hcmp1]; simp only [Bind.bind, bind_ok]
    by_cases hcmp2 : Slice.len ids < Slice.len structural
    · rw [if_pos hcmp2]; simp only [Bind.bind, bind_ok]
      refine novelty_top ids counts structural (Slice.len ids) hmax ?_
      have c1 : ids.val.length < counts.val.length := by
        simpa [Slice.len_val, Slice.length] using hcmp1
      have c2 : ids.val.length < structural.val.length := by
        simpa [Slice.len_val, Slice.length] using hcmp2
      simp only [scanN, Slice.len_val, Slice.length]
      omega
    · rw [if_neg hcmp2]; simp only [Bind.bind, bind_ok]
      refine novelty_top ids counts structural (Slice.len structural) hmax ?_
      have c1 : ids.val.length < counts.val.length := by
        simpa [Slice.len_val, Slice.length] using hcmp1
      have c2 : ¬ ids.val.length < structural.val.length := by
        simpa [Slice.len_val, Slice.length] using hcmp2
      simp only [scanN, Slice.len_val, Slice.length]
      omega
  · rw [if_neg hcmp1]; simp only [Bind.bind, bind_ok]
    by_cases hcmp2 : Slice.len counts < Slice.len structural
    · rw [if_pos hcmp2]; simp only [Bind.bind, bind_ok]
      refine novelty_top ids counts structural (Slice.len counts) hmax ?_
      have c1 : ¬ ids.val.length < counts.val.length := by
        simpa [Slice.len_val, Slice.length] using hcmp1
      have c2 : counts.val.length < structural.val.length := by
        simpa [Slice.len_val, Slice.length] using hcmp2
      simp only [scanN, Slice.len_val, Slice.length]
      omega
    · rw [if_neg hcmp2]; simp only [Bind.bind, bind_ok]
      refine novelty_top ids counts structural (Slice.len structural) hmax ?_
      have c1 : ¬ ids.val.length < counts.val.length := by
        simpa [Slice.len_val, Slice.length] using hcmp1
      have c2 : ¬ counts.val.length < structural.val.length := by
        simpa [Slice.len_val, Slice.length] using hcmp2
      simp only [scanN, Slice.len_val, Slice.length]
      omega

theorem novelty_count_nonneg (ids : Slice Std.I64) (counts : Slice Std.I64)
    (structural : Slice Bool)
    (hmax : (scanN ids.val counts.val structural.val : Int) ≤ I64.max) :
    ∃ ν, cores.components.novelty_count ids counts structural = ok ν ∧ 0 ≤ ν.val := by
  obtain ⟨ν, hν, hval⟩ := novelty_count_spec ids counts structural hmax
  exact ⟨ν, hν, by omega⟩

theorem novelty_count_le_len (ids : Slice Std.I64) (counts : Slice Std.I64)
    (structural : Slice Bool)
    (hmax : (scanN ids.val counts.val structural.val : Int) ≤ I64.max) :
    ∃ ν, cores.components.novelty_count ids counts structural = ok ν ∧
      ν.val ≤ (scanN ids.val counts.val structural.val : Int) := by
  obtain ⟨ν, hν, hval⟩ := novelty_count_spec ids counts structural hmax
  have hval' : ν.val =
      (countUpTo (counted ids.val counts.val structural.val)
        (scanN ids.val counts.val structural.val) : Int) := by
    simpa [novCount] using hval
  have := countUpTo_le (counted ids.val counts.val structural.val)
    (scanN ids.val counts.val structural.val)
  exact ⟨ν, hν, by omega⟩

theorem novelty_count_le_distinct (ids : Slice Std.I64) (counts : Slice Std.I64)
    (structural : Slice Bool)
    (hmax : (scanN ids.val counts.val structural.val : Int) ≤ I64.max) :
    ∃ ν, cores.components.novelty_count ids counts structural = ok ν ∧
      ν.val ≤ (((ids.val.take (scanN ids.val counts.val structural.val))
        |>.map (fun x => x.val)).toFinset.card : Int) := by
  obtain ⟨ν, hν, hval⟩ := novelty_count_spec ids counts structural hmax
  have hval' : ν.val =
      (countUpTo (counted ids.val counts.val structural.val)
        (scanN ids.val counts.val structural.val) : Int) := by
    simpa [novCount] using hval
  have hmono : countUpTo (counted ids.val counts.val structural.val)
        (scanN ids.val counts.val structural.val)
      ≤ countUpTo (firstAt ids.val) (scanN ids.val counts.val structural.val) :=
    countUpTo_mono (fun j _ hc => hc.2.2)
  have hlen : scanN ids.val counts.val structural.val ≤ ids.val.length := by
    simp only [scanN]; omega
  have hdist := countUpTo_firstAt_eq_distinct ids.val (scanN ids.val counts.val structural.val) hlen
  exact ⟨ν, hν, by omega⟩

end IntentCores
