import Cutoff

/-! Bounds on Euclidean division depth and intermediate integer sizes
for a single record's price test. No bound on the number of records is
assumed or deduced. -/
namespace Renewal.Floor
open Xad

def steps (m a : Nat) : Nat :=
  if _h : m = 0 then 0 else
    if a%m = 0 then 1 else 1 + steps (a%m) m
termination_by m
decreasing_by exact Nat.mod_lt _ (Nat.pos_of_ne_zero _h)

theorem shrink {x m : Nat} (pos : 0 < x) (le : x < m) : 2*(m%x) < m := by
  have sm := Nat.mod_lt m pos
  have hi : m%x ≤ m-x := by
    rw [Nat.mod_eq_sub_mod (Nat.le_of_lt le)]
    exact Nat.mod_le _ _
  omega

theorem two_per_bit (k : Nat) {m : Nat} (small : m < 2^k) (a : Nat) :
    steps m a ≤ 2*k := by
  induction k generalizing m a with
  | zero =>
    rw [Nat.pow_zero] at small
    rw [show m = 0 by omega,steps,dif_pos rfl]
    decide
  | succ k ih =>
    rw [Nat.pow_succ] at small
    rw [steps]
    split
    · omega
    · rename_i h
      split
      · omega
      · rename_i h'
        have pos := Nat.pos_of_ne_zero h'
        have bound := shrink pos (Nat.mod_lt a (Nat.pos_of_ne_zero h))
        rw [steps,dif_neg h']
        have next := ih (m := m%(a%m)) (by omega) (a%m)
        split <;> omega

theorem sum_bound {n : Nat} {f : Nat → Nat} {k : Nat} (le : ∀ i < n, f i ≤ k) :
    sum n f ≤ n*k := by
  induction n with
  | zero => simp [sum]
  | succ n ih =>
    rw [sum.eq_2,Nat.succ_mul]
    exact Nat.add_le_add (ih (fun _ h => le _ (by omega))) (le n (by omega))

theorem value_bound (n m a b : Nat) : fast n m a b ≤ n*(n*a+b) := by
  rw [fast_correct,slow]
  apply sum_bound
  intro i hi
  exact Nat.le_trans (Nat.div_le_self _ _)
    (Nat.add_le_add_right (Nat.mul_le_mul_right _ (Nat.le_of_lt hi)) _)

/-- `fast` only adds nonnegative terms. Bounding the whole result also
bounds the accumulated quotient terms and each of their products. -/
structure Words (n m a b : Nat) : Prop where
  modulus : 0 < m ∧ m < 2^128
  factors : n < 2^128 ∧ a < 2^128 ∧ b < 2^128
  triangle : (n-1)*n < 2^128
  y : n*(a%m) + b%m < 2^128
  result : fast n m a b < 2^128

inductive Safe : Nat → Nat → Nat → Nat → Prop
  | base {n m a b} : Words n m a b → a%m = 0 → Safe n m a b
  | next {n m a b} : Words n m a b → a%m ≠ 0 →
      Safe ((n*(a%m)+b%m)/m) (a%m) m ((n*(a%m)+b%m)%m) → Safe n m a b

theorem safe (n m a b : Nat)
    (len : n ≤ capacity+1) (pos : 0 < m) (modulus : m ≤ capacity)
    (factor : a ≤ capacity) (offset : b ≤ capacity*capacity) : Safe n m a b := by
  induction m using Nat.strongRecOn generalizing n a b with
  | ind m ih =>
    have rem := Nat.mod_lt a pos
    have tail := Nat.mod_lt b pos
    have count : n*(a%m)+b%m < (n+1)*m := by
      have prod := Nat.mul_le_mul_left n (Nat.le_of_lt rem)
      rw [Nat.succ_mul]
      omega
    have size : Words n m a b := by
      have sum := Nat.add_le_add (Nat.mul_le_mul len factor) offset
      have value := Nat.le_trans (value_bound n m a b) (Nat.mul_le_mul len sum)
      have tri := Nat.mul_le_mul (Nat.sub_le n 1) len
      have triBound := Nat.le_trans tri (Nat.mul_le_mul_right _ len)
      have bound := Nat.lt_of_lt_of_le count (Nat.mul_le_mul (Nat.succ_le_succ len) modulus)
      unfold capacity at *
      exact ⟨⟨pos,by omega⟩,⟨by omega,by omega,by omega⟩,by omega,by omega,by omega⟩
    by_cases zero : a%m = 0
    · exact .base size zero
    · apply Safe.next size zero
      apply ih _ rem
      · have : (n*(a%m)+b%m)/m < n+1 := (Nat.div_lt_iff_lt_mul pos).mpr count
        omega
      · exact Nat.pos_of_ne_zero zero
      · omega
      · exact modulus
      · have next := Nat.mod_lt (n*(a%m)+b%m) pos
        unfold capacity at *
        omega

theorem cost_resources {b : Range} {g : Nat}
    (ordered : b.lo ≤ b.hi) (span : b.hi ≤ capacity) (den : g ≤ capacity) :
    steps (max retainedLimit g) retainedLimit ≤ 76 ∧
    Safe (b.hi+1-b.lo) (max retainedLimit g) retainedLimit (b.lo*retainedLimit) := by
  have limit : retainedLimit ≤ capacity := Nat.sub_le _ _
  have cap := Nat.max_le.mpr ⟨limit,den⟩
  have pos := retained_positive
  exact ⟨two_per_bit 38 (Nat.lt_of_le_of_lt cap (by decide)) _,
    safe _ _ _ _ (by omega) (by omega) cap limit (Nat.mul_le_mul (by omega) limit)⟩

end Renewal.Floor
