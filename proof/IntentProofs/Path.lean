import IntentProofs.Novelty

/-! # W15b-T3 — `stays_inside` (cores::path)

The extracted core decides lexical containment from the segment kinds: the path
never climbs above its starting directory (every `..` finds positive depth) and
never resets to an absolute root.  This file defines the model (`countP`/`countN`/
`noAbs`) and proves against the frozen artifact `IntentProofs/Extract.lean`:

* `stays_inside_spec`          — the exact predicate: total under the explicit
  precondition `len(kinds) ≤ i64::MAX` (the `depth += 1` counter cannot overflow),
  and `r = true ↔ contained kinds`, where `contained` says: at every prefix the
  number of `..` segments never exceeds the number of ordinary segments (no `..`
  above the root) and no absolute-root segment occurs (no absolute reset);
* `stays_inside_contained`     — admitted ⇒ contained (containment);
* `stays_inside_admits_inside` — contained ⇒ admitted (completeness).

The statements fail on a mutant that lets an out-of-band value through (e.g. a
`..` above the root that is a no-op instead of a denial, or an absolute segment
that does not set `ok = false`). -/

open Aeneas Aeneas.Std Result

namespace IntentCores

set_option maxHeartbeats 1000000

open Novelty

namespace PathModel

/-- Number of `..` segments among the first `m` kinds. -/
def countP (kinds : List Std.I64) (m : Nat) : Nat :=
  countUpTo (fun k => kinds[k]? = some cores.path.PARENT) m

/-- Number of ordinary segments among the first `m` kinds. -/
def countN (kinds : List Std.I64) (m : Nat) : Nat :=
  countUpTo (fun k => kinds[k]? = some cores.path.NORMAL) m

instance decKindP (kinds : List Std.I64) (j : Nat) :
    Decidable (kinds[j]? = some cores.path.PARENT) := by infer_instance

instance decKindN (kinds : List Std.I64) (j : Nat) :
    Decidable (kinds[j]? = some cores.path.NORMAL) := by infer_instance

theorem countP_succ (kinds : List Std.I64) (m : Nat) :
    countP kinds (m + 1)
      = countP kinds m + (if kinds[m]? = some cores.path.PARENT then 1 else 0) :=
  countUpTo_succ _ _

theorem countN_succ (kinds : List Std.I64) (m : Nat) :
    countN kinds (m + 1)
      = countN kinds m + (if kinds[m]? = some cores.path.NORMAL then 1 else 0) :=
  countUpTo_succ _ _

theorem countP_le (kinds : List Std.I64) (m : Nat) : countP kinds m ≤ m :=
  countUpTo_le _ _

theorem countN_le (kinds : List Std.I64) (m : Nat) : countN kinds m ≤ m :=
  countUpTo_le _ _

/-- No absolute-root segment among the first `m` kinds. -/
def noAbs (kinds : List Std.I64) (m : Nat) : Prop :=
  ∀ k < m, kinds[k]? ≠ some cores.path.ABSOLUTE

/-- Lexical containment up to `m` kinds: no `..` above the root at any prefix
(`countP ≤ countN` is exactly "every `..` finds positive depth") and no absolute
reset so far. -/
def insideUpTo (kinds : List Std.I64) (m : Nat) : Prop :=
  (∀ k ≤ m, countP kinds k ≤ countN kinds k) ∧ noAbs kinds m

/-- The full containment predicate: `insideUpTo` at the end of the path. -/
def contained (kinds : List Std.I64) : Prop := insideUpTo kinds kinds.length

theorem insideUpTo_mono {kinds : List Std.I64} {m n : Nat} (h : m ≤ n)
    (hn : insideUpTo kinds n) : insideUpTo kinds m := by
  rcases hn with ⟨hcounts, hnoabs⟩
  exact ⟨fun k hk => hcounts k (by omega), fun k hk => hnoabs k (by omega)⟩

end PathModel

open PathModel

/-! ### Evaluation helpers on the frozen artifact -/

theorem i64_sub_eq (x y : Std.I64) (hmin : I64.min ≤ x.val - y.val)
    (hmax : x.val - y.val ≤ I64.max) :
    ∃ z, x - y = ok z ∧ z.val = x.val - y.val := by
  obtain ⟨z, hz, hzval⟩ := WP.spec_imp_exists
    (I64.sub_spec (x := x) (y := y) (by simpa using hmin) (by simpa using hmax))
  exact ⟨z, hz, by simpa using hzval⟩

/-! ### The loop (frozen artifact `cores::path::stays_inside_loop`) -/

theorem stays_inside_loop_spec (kinds : Slice Std.I64)
    (hmax : (kinds.val.length : Int) ≤ I64.max) :
    ∃ r, cores.path.stays_inside_loop kinds 0#i64 true 0#usize = ok r ∧
      (r = true ↔ contained kinds.val) := by
  have h := loop.spec_decr_nat
    (measure := fun s : Std.I64 × Bool × Std.Usize => kinds.val.length - s.2.2.val)
    (inv := fun s : Std.I64 × Bool × Std.Usize =>
      (s.2.2.val ≤ kinds.val.length ∧ 0 ≤ s.1.val
        ∧ s.1.val ≤ (countN kinds.val s.2.2.val : Int)
        ∧ (s.2.1 = true ↔ insideUpTo kinds.val s.2.2.val)
        ∧ (s.2.1 = true →
            s.1.val + (countP kinds.val s.2.2.val : Int)
              = (countN kinds.val s.2.2.val : Int))))
    (post := fun r => (r = true ↔ contained kinds.val))
    (body := fun s : Std.I64 × Bool × Std.Usize =>
      cores.path.stays_inside_loop.body kinds s.1 s.2.1 s.2.2)
    (x := (0#i64, true, 0#usize))
    (hBody := by
      rintro ⟨depth, okb, i⟩ hst
      change i.val ≤ kinds.val.length ∧ 0 ≤ depth.val
        ∧ depth.val ≤ (countN kinds.val i.val : Int)
        ∧ (okb = true ↔ insideUpTo kinds.val i.val)
        ∧ (okb = true →
            depth.val + (countP kinds.val i.val : Int) = (countN kinds.val i.val : Int)) at hst
      rcases hst with ⟨hle, hnonneg, hboundN, hiff, hdepth⟩
      have hcountP : countP kinds.val i.val ≤ i.val := countP_le kinds.val i.val
      have hcountN : countN kinds.val i.val ≤ i.val := countN_le kinds.val i.val
      rw [WP.spec_equiv_exists]
      simp only [cores.path.stays_inside_loop.body]
      by_cases hcmp : i < Slice.len kinds
      · rw [if_pos hcmp]; simp only [Bind.bind, bind_ok]
        -- One more segment.
        have hcmp' : i.val < (Slice.len kinds).val := by simpa using hcmp
        have hilen : i.val < kinds.val.length := by
          simpa [Slice.len_val, Slice.length] using hcmp'
        rw [slice_index_eq kinds i hilen]
        simp only [Bind.bind, bind_ok]
        have hkget : kinds.val[i.val]? = some kinds.val[i.val] :=
          List.getElem?_eq_getElem hilen
        -- Absolute root reset: denial.
        by_cases habs : kinds.val[i.val] = cores.path.ABSOLUTE
        · rw [if_pos habs]
          obtain ⟨zi, hzi, hzival⟩ := usize_add_eq i 1#usize (by
            have hlen := Slice.property kinds
            have hone : (1#usize).val = 1 := by simp
            omega)
          rw [hzi]; simp only [Bind.bind, bind_ok]
          refine ⟨ControlFlow.cont (depth, false, zi), rfl, ?_⟩
          show (zi.val ≤ kinds.val.length ∧ 0 ≤ depth.val
              ∧ depth.val ≤ (countN kinds.val zi.val : Int)
              ∧ (false = true ↔ insideUpTo kinds.val zi.val)
              ∧ (false = true →
                  depth.val + (countP kinds.val zi.val : Int)
                    = (countN kinds.val zi.val : Int)))
            ∧ kinds.val.length - zi.val < kinds.val.length - i.val
          have hzival' : zi.val = i.val + 1 := by simpa using hzival
          have hcountN' : countN kinds.val (i.val + 1) = countN kinds.val i.val := by
            rw [countN_succ, if_neg (fun hc => by
              simp [hkget, habs, cores.path.ABSOLUTE, cores.path.NORMAL] at hc)] <;> omega
          refine ⟨⟨?_, ?_, ?_, ?_, ?_⟩, ?_⟩
          · omega
          · omega
          · rw [hzival', hcountN'] <;> omega
          · constructor <;> intro hcon
            · simp at hcon
            · have hnoabs := hcon.2 i.val (by omega)
              simp [hkget, habs] at hnoabs
          · intro hcon; simp at hcon
          · omega
        · -- `..` or ordinary segment.
          by_cases hparent : kinds.val[i.val] = cores.path.PARENT
          · rw [if_neg habs, if_pos hparent]
            by_cases hdpos : depth > 0#i64
            · -- `..` at positive depth: descend.
              rw [if_pos hdpos]
              have hdpos' : 0 < depth.val := by simpa using hdpos
              have hmin : I64.min ≤ depth.val - 1 := by
                have hmin0 : I64.min ≤ (0 : Int) := by simp [I64.min_eq]
                omega
              have hmax' : depth.val - 1 ≤ I64.max := by omega
              obtain ⟨zd, hd, hdval⟩ := i64_sub_eq depth 1#i64
                (by simpa using hmin) (by simpa using hmax')
              rw [hd]; simp only [Bind.bind, bind_ok]
              obtain ⟨zi, hzi, hzival⟩ := usize_add_eq i 1#usize (by
                have hlen := Slice.property kinds
                have hone : (1#usize).val = 1 := by simp
                omega)
              rw [hzi]; simp only [Bind.bind, bind_ok]
              refine ⟨ControlFlow.cont (zd, okb, zi), rfl, ?_⟩
              show (zi.val ≤ kinds.val.length ∧ 0 ≤ zd.val
                  ∧ zd.val ≤ (countN kinds.val zi.val : Int)
                  ∧ (okb = true ↔ insideUpTo kinds.val zi.val)
                  ∧ (okb = true →
                      zd.val + (countP kinds.val zi.val : Int)
                        = (countN kinds.val zi.val : Int)))
                ∧ kinds.val.length - zi.val < kinds.val.length - i.val
              have hdval' : zd.val = depth.val - 1 := by simpa using hdval
              have hzival' : zi.val = i.val + 1 := by simpa using hzival
              have hcountP' : countP kinds.val (i.val + 1) = countP kinds.val i.val + 1 := by
                rw [countP_succ, if_pos (by simpa [hkget] using hparent)] <;> omega
              have hcountN' : countN kinds.val (i.val + 1) = countN kinds.val i.val := by
                rw [countN_succ, if_neg (fun hc => by
                  simp [hkget, hparent, cores.path.PARENT, cores.path.NORMAL] at hc)]
                omega
              refine ⟨⟨?_, ?_, ?_, ?_, ?_⟩, ?_⟩
              · omega
              · omega
              · rw [hzival', hcountN'] <;> omega
              · constructor
                · intro h
                  have hok : okb = true := h
                  rw [hiff] at h
                  refine ⟨fun k hk => ?_, ?_⟩
                  · by_cases hk' : k = i.val + 1
                    · subst hk'
                      rw [hcountP', hcountN']
                      have hdp := hdepth hok
                      omega
                    · exact h.1 k (by omega)
                  · intro k hk
                    by_cases hk' : k = i.val
                    · subst hk'
                      intro hc
                      simp [hkget, habs] at hc
                    · exact h.2 k (by omega)
                · intro h
                  rw [hiff]
                  exact ⟨fun k hk => h.1 k (by omega), fun k hk => h.2 k (by omega)⟩
              · intro h
                have hdp := hdepth h
                rw [hzival', hcountP', hcountN'] <;> omega
              · omega
            · -- `..` above the root: denial.
              rw [if_neg hdpos]
              have hdpos' : ¬ 0 < depth.val := by simpa using hdpos
              obtain ⟨zi, hzi, hzival⟩ := usize_add_eq i 1#usize (by
                have hlen := Slice.property kinds
                have hone : (1#usize).val = 1 := by simp
                omega)
              rw [hzi]; simp only [Bind.bind, bind_ok]
              refine ⟨ControlFlow.cont (depth, false, zi), rfl, ?_⟩
              show (zi.val ≤ kinds.val.length ∧ 0 ≤ depth.val
                  ∧ depth.val ≤ (countN kinds.val zi.val : Int)
                  ∧ (false = true ↔ insideUpTo kinds.val zi.val)
                  ∧ (false = true →
                      depth.val + (countP kinds.val zi.val : Int)
                        = (countN kinds.val zi.val : Int)))
                ∧ kinds.val.length - zi.val < kinds.val.length - i.val
              have hzival' : zi.val = i.val + 1 := by simpa using hzival
              have hcountP' : countP kinds.val (i.val + 1) = countP kinds.val i.val + 1 := by
                rw [countP_succ, if_pos (by simpa [hkget] using hparent)] <;> omega
              have hcountN' : countN kinds.val (i.val + 1) = countN kinds.val i.val := by
                rw [countN_succ, if_neg (fun hc => by
                  simp [hkget, hparent, cores.path.PARENT, cores.path.NORMAL] at hc)]
                omega
              refine ⟨⟨?_, ?_, ?_, ?_, ?_⟩, ?_⟩
              · omega
              · omega
              · rw [hzival', hcountN'] <;> omega
              · constructor <;> intro hcon
                · simp at hcon
                · -- containment fails at the `..`-above-root prefix.
                  have hin := hcon.1 (i.val + 1) (by omega)
                  rw [hcountP', hcountN'] at hin
                  by_cases hok : okb = true
                  · have hdp := hdepth hok
                    omega
                  · exact (hok (hiff.mpr (insideUpTo_mono (by omega) hcon))).elim
              · intro hcon; simp at hcon
              · omega
          · -- Ordinary / current / unknown segment.
            rw [if_neg habs, if_neg hparent]
            by_cases hnormal : kinds.val[i.val] = cores.path.NORMAL
            · rw [if_pos hnormal]
              have hmin : I64.min ≤ depth.val + 1 := by
                have hmin0 : I64.min ≤ (0 : Int) := by simp [I64.min_eq]
                omega
              have hmax' : depth.val + 1 ≤ I64.max := by omega
              obtain ⟨zd, hd, hdval⟩ := i64_add_eq depth 1#i64
                (by simpa using hmin) (by simpa using hmax')
              rw [hd]; simp only [Bind.bind, bind_ok]
              obtain ⟨zi, hzi, hzival⟩ := usize_add_eq i 1#usize (by
                have hlen := Slice.property kinds
                have hone : (1#usize).val = 1 := by simp
                omega)
              rw [hzi]; simp only [Bind.bind, bind_ok]
              refine ⟨ControlFlow.cont (zd, okb, zi), rfl, ?_⟩
              show (zi.val ≤ kinds.val.length ∧ 0 ≤ zd.val
                  ∧ zd.val ≤ (countN kinds.val zi.val : Int)
                  ∧ (okb = true ↔ insideUpTo kinds.val zi.val)
                  ∧ (okb = true →
                      zd.val + (countP kinds.val zi.val : Int)
                        = (countN kinds.val zi.val : Int)))
                ∧ kinds.val.length - zi.val < kinds.val.length - i.val
              have hdval' : zd.val = depth.val + 1 := by simpa using hdval
              have hzival' : zi.val = i.val + 1 := by simpa using hzival
              have hcountP' : countP kinds.val (i.val + 1) = countP kinds.val i.val := by
                rw [countP_succ, if_neg (fun hc => by
                  simp [hkget, hnormal, cores.path.NORMAL, cores.path.PARENT] at hc)] <;> omega
              have hcountN' : countN kinds.val (i.val + 1) = countN kinds.val i.val + 1 := by
                rw [countN_succ, if_pos (by simpa [hkget] using hnormal)] <;> omega
              refine ⟨⟨?_, ?_, ?_, ?_, ?_⟩, ?_⟩
              · omega
              · omega
              · rw [hzival', hcountN'] <;> omega
              · constructor
                · intro h
                  have hok : okb = true := h
                  rw [hiff] at h
                  refine ⟨fun k hk => ?_, ?_⟩
                  · by_cases hk' : k = i.val + 1
                    · subst hk'
                      rw [hcountP', hcountN']
                      have := h.1 i.val (by omega)
                      omega
                    · exact h.1 k (by omega)
                  · intro k hk
                    by_cases hk' : k = i.val
                    · subst hk'
                      intro hc
                      simp [hkget, habs] at hc
                    · exact h.2 k (by omega)
                · intro h
                  rw [hiff]
                  exact ⟨fun k hk => h.1 k (by omega), fun k hk => h.2 k (by omega)⟩
              · intro h
                have hdp := hdepth h
                rw [hzival', hcountP', hcountN'] <;> omega
              · omega
            · rw [if_neg hnormal]
              obtain ⟨zi, hzi, hzival⟩ := usize_add_eq i 1#usize (by
                have hlen := Slice.property kinds
                have hone : (1#usize).val = 1 := by simp
                omega)
              rw [hzi]; simp only [Bind.bind, bind_ok]
              refine ⟨ControlFlow.cont (depth, okb, zi), rfl, ?_⟩
              show (zi.val ≤ kinds.val.length ∧ 0 ≤ depth.val
                  ∧ depth.val ≤ (countN kinds.val zi.val : Int)
                  ∧ (okb = true ↔ insideUpTo kinds.val zi.val)
                  ∧ (okb = true →
                      depth.val + (countP kinds.val zi.val : Int)
                        = (countN kinds.val zi.val : Int)))
                ∧ kinds.val.length - zi.val < kinds.val.length - i.val
              have hzival' : zi.val = i.val + 1 := by simpa using hzival
              have hcountP' : countP kinds.val (i.val + 1) = countP kinds.val i.val := by
                rw [countP_succ, if_neg (fun hc => hparent (by simpa [hkget] using hc))] <;> omega
              have hcountN' : countN kinds.val (i.val + 1) = countN kinds.val i.val := by
                rw [countN_succ, if_neg (fun hc => hnormal (by simpa [hkget] using hc))] <;> omega
              refine ⟨⟨?_, ?_, ?_, ?_, ?_⟩, ?_⟩
              · omega
              · omega
              · rw [hzival', hcountN'] <;> omega
              · constructor
                · intro h
                  have hok : okb = true := h
                  rw [hiff] at h
                  refine ⟨fun k hk => ?_, ?_⟩
                  · by_cases hk' : k = i.val + 1
                    · subst hk'
                      rw [hcountP', hcountN']
                      exact h.1 i.val (by omega)
                    · exact h.1 k (by omega)
                  · intro k hk
                    by_cases hk' : k = i.val
                    · subst hk'
                      intro hc
                      simp [hkget, habs] at hc
                    · exact h.2 k (by omega)
                · intro h
                  rw [hiff]
                  exact ⟨fun k hk => h.1 k (by omega), fun k hk => h.2 k (by omega)⟩
              · intro h
                have hdp := hdepth h
                rw [hzival', hcountP', hcountN'] <;> omega
              · omega
      · rw [if_neg hcmp]
        -- Exit: `i = len`, so the prefix scan is the whole path.
        have hcmp' : ¬ i.val < (Slice.len kinds).val := by simpa using hcmp
        have hi1 : i.val = kinds.val.length := by
          have h2 : ¬ i.val < kinds.val.length := by
            simpa [Slice.len_val, Slice.length] using hcmp'
          omega
        refine ⟨ControlFlow.done okb, rfl, ?_⟩
        rw [hi1] at hiff
        exact hiff)
    (hInv := by
      change (0#usize).val ≤ kinds.val.length ∧ 0 ≤ (0#i64).val
        ∧ (0#i64).val ≤ (countN kinds.val (0#usize).val : Int)
        ∧ ((true : Bool) = true ↔ insideUpTo kinds.val (0#usize).val)
        ∧ ((true : Bool) = true →
            (0#i64).val + (countP kinds.val (0#usize).val : Int)
              = (countN kinds.val (0#usize).val : Int))
      have hz : (0#usize).val = 0 := by simp
      have hzi : (0#i64).val = 0 := by simp
      rw [hz, hzi]
      have hcount0 : countP kinds.val 0 = 0 ∧ countN kinds.val 0 = 0 := by
        constructor <;> rfl
      refine ⟨by omega, by omega, by omega, ?_, ?_⟩
      · constructor
        · intro
          exact ⟨fun k hk => by
            have : k = 0 := by omega
            subst this
            simp [hcount0], fun k hk => absurd hk (by omega)⟩
        · intro; rfl
      · intro; rw [hcount0.1, hcount0.2]; omega)
  exact WP.spec_imp_exists h

theorem stays_inside_spec (kinds : Slice Std.I64)
    (hmax : (kinds.val.length : Int) ≤ I64.max) :
    ∃ r, cores.path.stays_inside kinds = ok r ∧ (r = true ↔ contained kinds.val) :=
  stays_inside_loop_spec kinds hmax

/-- Containment: when the core admits (`r = true`), the path never climbs above
the root and never resets to an absolute root. -/
theorem stays_inside_contained (kinds : Slice Std.I64)
    (hmax : (kinds.val.length : Int) ≤ I64.max) :
    ∃ r, cores.path.stays_inside kinds = ok r ∧ (r = true → contained kinds.val) := by
  obtain ⟨r, hr, hiff⟩ := stays_inside_spec kinds hmax
  exact ⟨r, hr, hiff.mp⟩

/-- Completeness: a contained path is admitted. -/
theorem stays_inside_admits_inside (kinds : Slice Std.I64)
    (hmax : (kinds.val.length : Int) ≤ I64.max) :
    ∃ r, cores.path.stays_inside kinds = ok r ∧ (contained kinds.val → r = true) := by
  obtain ⟨r, hr, hiff⟩ := stays_inside_spec kinds hmax
  exact ⟨r, hr, hiff.mpr⟩

end IntentCores

/-! ## Build status (verified 2026-09-30)

This file compiles: `lake build` from `proof/` completes **1711 jobs green**
against `../../aeneas` @ `557f7a15` (Lean `v4.31.0`, Batteries pinned by
`lake-manifest.json`). Forcing a clean rebuild of this module (removing
`Path.olean` and rebuilding) regenerates it with no error.

An earlier note appended here claimed the proof term failed under the
then-current toolchain (attempts 1-4, 2026-09-27/28, driven by an upstream
Batteries API break that the Ptyktos aeneas fork worked around). That state
does **not** reproduce in this checkout, so the register row for `stays_inside`
is `Aeneas (W15b)` (proved), not `owed`. The theorems themselves are unchanged;
only the build-status claim was corrected during the origin/main reconciliation.
-/
