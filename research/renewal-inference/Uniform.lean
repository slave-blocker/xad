import Xad.Classic
import Compact

/-! A constant number of digit rows with *positive* public weights.
This optional layout is separate from the inference rule. The latter
already works with the original full-range credit proof. -/
namespace Renewal.Uniform
open Xad Xad.Classic

theorem join {p q n xs ys} (a : Plan p q xs) (b : Plan q n ys) :
    Plan p n (xs ++ ys) := by
  induction a with
  | done => exact b
  | add low hi ok _ ih => exact .add low hi ok (ih b)

theorem power_residue (k : Nat) : 6^k % 5 = 1 := by
  induction k with
  | zero => decide
  | succ k ih => rw [Nat.pow_succ]; omega

theorem power_floor (k : Nat) : 1 + 5*k ≤ 6^k := by
  induction k with
  | zero => decide
  | succ k ih => rw [Nat.pow_succ]; omega

/-- Synthesize k base-six digits backwards. Choose the largest legal
predecessor with at least one unit of weight left for the last digit. -/
def previous (k p : Nat) := min (6^k) (p-5)

def full : Nat → Nat → List Place
  | 0, _ => []
  | k+1, p =>
    let q := previous k p
    full k q ++ [⟨5,(p-q)/5⟩]

theorem full_plan {k p : Nat} (low : 1+5*k ≤ p) (high : p ≤ 6^k) (res : p%5 = 1) :
    Plan 1 p (full k p) ∧ (full k p).map Place.top = List.replicate k 5 := by
  induction k generalizing p with
  | zero =>
    have eq : p = 1 := by simp at high; omega
    subst p
    exact ⟨.done,rfl⟩
  | succ k ih =>
    rw [Nat.pow_succ] at high
    let q := previous k p
    have grow := power_floor k
    have mod := power_residue k
    have qlo : 1+5*k ≤ q := by dsimp only [q,previous]; omega
    have qhi : q ≤ 6^k := Nat.min_le_left _ _
    have qres : q%5 = 1 := by dsimp only [q,previous]; omega
    have last : q+5 ≤ p ∧ p ≤ q*6 := by dsimp only [q,previous]; omega
    obtain ⟨plan,shape⟩ := ih qlo qhi qres
    rw [full]
    refine ⟨join plan (.add (by change 1 ≤ (p-q)/5; omega)
      (by change (p-q)/5 ≤ q; omega) (.inr (.inr rfl)) ?_),?_⟩
    · change Plan (q+5*((p-q)/5)) p []
      rw [show q+5*((p-q)/5) = p by omega]
      exact .done
    · change (full k q ++ [_]).map Place.top = _
      rw [List.map_append,shape]
      simp only [List.map_cons,List.map_nil]
      exact List.append_replicate_replicate (m := 1)

def startBits (n : Nat) := min (6^14) (1 + 5*((n-3)/5))
def first (n p : Nat) := min p (n-p-1)
def tail (n p : Nat) : List Place := [⟨1,first n p⟩,⟨1,n-p-first n p⟩]

def placesFor (n : Nat) := full 14 (startBits n) ++ tail n (startBits n)
def pattern := List.replicate 14 5 ++ [1,1]

theorem tail_plan {p n : Nat} (pos : 0 < p) (low : p+2 ≤ n) (high : n ≤ 4*p) :
    Plan p n (tail n p) := by
  unfold tail first
  refine .add (by omega) (by omega) (.inl rfl) (.add (by omega) (by omega) (.inl rfl) ?_)
  rw [show p + 1 * min p (n-p-1) + 1 * (n-p-min p (n-p-1)) = n by omega]
  exact .done

theorem layout {n : Nat} (low : 73 ≤ n) (high : n ≤ capacity) :
    Plan 1 n (placesFor n) ∧ (placesFor n).map Place.top = pattern := by
  unfold capacity at high
  have a : 1+5*14 ≤ startBits n := by unfold startBits; omega
  have b : startBits n ≤ 6^14 := Nat.min_le_left _ _
  have c : startBits n % 5 = 1 := by unfold startBits; omega
  have room : startBits n + 2 ≤ n ∧ n ≤ 4*startBits n := by unfold startBits; omega
  obtain ⟨ok,shape⟩ := full_plan a b c
  exact ⟨join ok (tail_plan (by omega) room.1 room.2),
    by rw [placesFor,List.map_append,shape]; rfl⟩

theorem represents {n x : Nat} (low : 73 ≤ n) (high : n ≤ capacity) :
    Encodes (placesFor n) x ↔ x < n := by
  have ok := (layout low high).1
  constructor
  · rintro ⟨ds,shapeOK,good,rfl⟩
    have eq := span_exact ok
    rw [← shapeOK,shape_span] at eq
    have bound := digit_bound ds (n-1) good (by omega)
    omega
  · intro hx
    obtain ⟨a,ds,ha,shape,good,eq⟩ := coverage ok hx
    exact ⟨ds,shape,good,by omega⟩

/-- Offset one, with a fee outside the net amount. The same 16 places
serve a fixed public ceiling and the ordinary full-range receipt. -/
theorem one_column {fee ceiling net : Nat} (room : fee+73 ≤ ceiling) (cap : ceiling ≤ capacity) :
    (0 < net ∧ Encodes (placesFor (ceiling-fee)) (net-1)) ↔
      0 < net ∧ net+fee ≤ ceiling := by
  rw [represents (by omega) (by omega)]
  omega

theorem minimum {p n ps} (valid : Plan p n ps) :
    p + total id (ps.map Place.top) ≤ n := by
  induction valid with
  | done => exact Nat.le_refl _
  | @add p n w d ps one _ _ _ ih =>
    have inc : d ≤ d*w := Nat.le_mul_of_pos_right _ one
    simp only [List.map_cons,total_cons,id_eq]
    omega

theorem positive_limit {n ps} (valid : Plan 1 n ps) (same : ps.map Place.top = pattern) :
    73 ≤ n := by
  have h := minimum valid
  rw [same] at h
  exact h

theorem ordinary_plan : placesFor capacity = places (capacity-1) := by decide

end Renewal.Uniform
