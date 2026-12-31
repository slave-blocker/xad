import Xad.Polynomial

/-! A checked product of two monic factors assigns each alphabet entry
to one of them, including repeated entries. The proof uses the elementary
root identity. It assumes no unique factorization theorem. -/
namespace Xad.Poly
open Scalar Scalar.Laws
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]

def quotient (a : F) : List F → List F
  | [] => []
  | b :: bs => eval a (b :: bs) :: quotient a bs

omit [Laws F] [Add F] [OfNat F 0] in
theorem quotient_length (a : F) (bs : List F) : (quotient a bs).length = bs.length := by
  induction bs with
  | nil => rfl
  | cons _ _ ih => simp only [quotient, List.length_cons, ih]

theorem cancel_pad (a b c : F) : (a - b) + (b + c) = a + c := by
  rw [← add_assoc, sub_add]

theorem root_identity (a c : F) (p : List F) (u : Series F) :
    action (c::p) u = plus (scale (eval a (c::p)) u) (linear a (action (quotient a p) u)) := by
  induction p generalizing c with
  | nil =>
    funext j
    simp only [action, quotient, eval, mul_one, linear, plus, scale, sub_mul, cancel_pad]
  | cons b bs ih =>
    rw [action, ih b, quotient]
    funext j
    cases j with
    | zero =>
      simp only [linear, plus, scale, shift, action, add_zero]
      rw [eval, sub_mul, mul_assoc, sub_add]
    | succ k =>
      simp only [linear, plus, scale, shift, action]
      have val : eval a (c::b::bs) = c - a * eval a (b::bs) := rfl
      rw [val, sub_mul, mul_assoc, mul_add, add_assoc, cancel_pad]
      rw [← add_assoc (eval a (b :: bs) * u k), add_comm (eval a (b :: bs) * u k),
          add_assoc (a * action (quotient a bs) u k)]

theorem divide_at_root {a : F} {p : List F} (root : eval a p = 0) :
    ∃ r : List F, p.length = r.length + 1 ∧
      (∀ u, action p u = linear a (action r u)) := by
  cases p with
  | nil => exact False.elim (nontrivial root)
  | cons c cs =>
    refine ⟨quotient a cs, by simp only [List.length_cons, quotient_length], ?_⟩
    intro u
    rw [root_identity a, root]
    funext j
    simp only [plus, scale, zero_mul, zero_add]

/-- First coefficient below the monic term. -/
def next : List F → F
  | [] => 0
  | [c] => c
  | _ :: b :: bs => next (b::bs)

theorem quotient_next (a b : F) (bs : List F) :
    next (quotient a (b::bs)) = next (b::bs) - a := by
  induction bs generalizing b with
  | nil => simp only [quotient, next, eval, mul_one]
  | cons c cs ih =>
    rw [quotient, quotient, next, next]
    exact ih c

theorem divide_with_next {a : F} {p : List F} (root : eval a p = 0) :
    ∃ r : List F, p.length = r.length + 1 ∧ next p = a + next r ∧
      ∀ u, action p u = linear a (action r u) := by
  cases p with
  | nil => exact False.elim (nontrivial root)
  | cons c cs =>
    refine ⟨quotient a cs, by simp only [List.length_cons, quotient_length], ?_, ?_⟩
    · cases cs with
      | nil =>
        simp only [eval, mul_one] at root
        have h := sub_add c a
        rw [root, zero_add] at h
        simpa only [next, quotient, add_zero] using h.symm
      | cons b bs => rw [quotient_next, next, add_comm, sub_add]
    · intro u
      rw [root_identity a, root]
      funext j
      simp only [plus, scale, zero_mul, zero_add]

/-- Preserve multiplicity and original order in each of two parts. -/
inductive Partition {α : Type} : List α → List α → List α → Prop
  | nil : Partition [] [] []
  | left {x xs l r} : Partition xs l r → Partition (x::xs) (x::l) r
  | right {x xs l r} : Partition xs l r → Partition (x::xs) l (x::r)

def sum : List F → F
  | [] => 0
  | c :: cs => c + sum cs

/-- At each step the root belongs to at least one factor. Cancel that
linear term on both sides before recursing on the remaining multiset. -/
theorem split_factors {p q roots : List F}
    (len : p.length + q.length = roots.length)
    (eq : action p (action q unit) = product roots) :
    ∃ l r, Partition roots l r ∧ p.length = l.length ∧ q.length = r.length ∧
          next p = sum l ∧ next q = sum r := by
  induction roots generalizing p q with
  | nil =>
    have zero := List.length_eq_zero.mp (show p.length = 0 by simp at len; omega)
    have other := List.length_eq_zero.mp (show q.length = 0 by simp at len; omega)
    subst p q
    exact ⟨[], [], .nil, rfl, rfl, rfl, rfl⟩
  | cons a xs ih =>
    rw [List.length_cons] at len
    rcases root_side len eq with hp | hq
    · obtain ⟨r, size, coeff, pull⟩ := divide_with_next hp
      rw [pull, product] at eq
      obtain ⟨l, k, part, pl, qk, left, right⟩ :=
        ih (p := r) (q := q) (by omega) (linear_injective eq)
      exact ⟨a :: l, k, .left part, by simp only [List.length_cons, size, pl],
        qk, by rw [coeff, left, sum], right⟩
    · obtain ⟨r, size, coeff, pull⟩ := divide_with_next hq
      rw [pull, action_linear, product] at eq
      obtain ⟨l, k, part, pl, qk, left, right⟩ :=
        ih (p := p) (q := r) (by omega) (linear_injective eq)
      exact ⟨l, a :: k, .right part, pl, by simp only [List.length_cons, size, qk],
        left, by rw [coeff, right, sum]⟩

end Xad.Poly
