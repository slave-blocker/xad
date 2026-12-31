import Xad.Factors
import Xad.Encoding

/-! Digit extraction from normalized products. Setup normalization and
the finite alphabet table are explicit premises. No inference depends
on hiding the setup scales. -/
namespace Xad.Digits
open Scalar Scalar.Laws Poly
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q}

theorem square_forced {p2 p3 p4 t : F}
    (nz : p2 ≠ 0) (third : p3 = t * p2) (fourth : p4 = t * p3) (check : p4 = p2 * p2) :
    p2 = t * t := by
  apply cancel nz
  rw [← check, fourth, third, ← mul_assoc, mul_comm]

def power (t : F) : Nat → F
  | 0 => 1
  | n+1 => t * power t n

/-- Only powers actually used by the schedule need to be checked. -/
inductive Recurs (t : F) : Nat → F → Prop
  | zero : Recurs t 0 1
  | one {n z} : Recurs t n z → Recurs t (n+1) (t*z)
  | two {n z u} : Recurs t n z → u = t*t → Recurs t (n+2) (u*z)

theorem power_forced {t z : F} {n} (ok : Recurs t n z) : z = power t n := by
  induction ok with
  | zero => rfl
  | one _ ih => rw [ih]; rfl
  | two _ eq ih => rw [eq, ih, mul_assoc]; rfl

structure Entry (F : Type) where
  top : Nat
  weight : Nat
  alphabet : List F
  left : List F
  right : List F
  offset : F
  u : F
  v : F

def Entry.span (e : Entry F) := e.weight * e.top
def Entry.roots (e : Entry F) (t : F) := e.alphabet.map (fun x => e.offset + t * x)

/-- u and v include the leading scale of their respective factors. -/
def Entry.signal (m : Encoding F q) (e : Entry F) :=
  (e.u * Poly.next e.left + e.v * Poly.next e.right) -
  (e.u * (m.ofNat e.left.length * e.offset) + e.v * (m.ofNat e.right.length * e.offset))

/-- The public alphabet check ranges over all partitions of the right
size. The coordinate half is the inverse of two for the intended field. -/
def Table (m : Encoding F q) (half : F) (e : Entry F) :=
  ∀ l r, Partition e.alphabet l r → l.length = e.left.length →
    ∃ d : Nat, d ≤ e.top ∧ Poly.sum l = m.ofNat d - half * m.ofNat e.top ∧
      Poly.sum r = 0 - Poly.sum l

structure RowOK (m : Encoding F q) (half t : F) (e : Entry F) : Prop where
  alphabet : Table m half e
  scale : e.u - e.v = 1
  length : e.left.length + e.right.length = e.alphabet.length
  coefficients : action e.left (action e.right unit) = product (e.roots t)

theorem unmapped {α β} {ls : List α} {l r : List β} {f : α → β}
    (part : Partition (ls.map f) l r) :
    ∃ x y, Partition ls x y ∧ l = x.map f ∧ r = y.map f := by
  induction ls generalizing l r with
  | nil =>
    cases part
    exact ⟨[], [], .nil, rfl, rfl⟩
  | cons a xs ih =>
    cases part with
    | left rest =>
      obtain ⟨x, y, p, rfl, rfl⟩ := ih rest
      exact ⟨a::x, y, .left p, rfl, rfl⟩
    | right rest =>
      obtain ⟨x, y, p, rfl, rfl⟩ := ih rest
      exact ⟨x, a::y, .right p, rfl, rfl⟩

theorem affine_sum (m : Encoding F q) (u t : F) (l : List F) :
    Poly.sum (l.map (fun x => u + t * x)) = m.ofNat l.length * u + t * Poly.sum l := by
  induction l with
  | nil => simp only [List.map_nil, Poly.sum, List.length_nil, m.zero, mul_zero, zero_mul, add_zero]
  | cons c cs ih =>
    have one : m.ofNat 1 * u = u := by
      -- This identity requires the embedding to preserve the unit.
      rw [m.unit, one_mul]
    rw [List.map_cons, Poly.sum, ih, List.length_cons, m.plus, mul_comm (_ + _) u, mul_add,
        mul_comm u (m.ofNat 1), one, mul_comm u, Poly.sum, mul_add, add_pairs, add_comm u]

theorem remove_offset (u v a b x y : F) :
    u * (a + x) + v * (b + y) - (u * a + v * b) = u * x + v * y := by
  rw [mul_add, mul_add, add_pairs, add_comm, add_sub]

theorem unit_difference {u v : F} (h : u - v = 1) (x : F) :
    u * x + v * (0 - x) = x := by
  rw [mul_sub, mul_zero, add_negative, ← sub_mul, h, one_mul]

theorem extract_digit {half t : F} {e : Entry F} (check : RowOK m half t e) :
    ∃ d : Nat, d ≤ e.top ∧ e.signal m = t * (m.ofNat d - half * m.ofNat e.top) := by
  have length : e.left.length + e.right.length = (e.roots t).length := by
    simpa only [Entry.roots, List.length_map] using check.length
  obtain ⟨l,r,part,n,k,left,right⟩ := split_factors length check.coefficients
  obtain ⟨x,y,orig,rfl,rfl⟩ := unmapped part
  rw [List.length_map] at n k
  obtain ⟨d,hd,digit,neg⟩ := check.alphabet x y orig n.symm
  refine ⟨d,hd,?_⟩
  rw [Entry.signal, left, right, affine_sum m, affine_sum m, n, k,
      remove_offset, neg, mul_sub t 0, mul_zero, unit_difference check.scale, digit]

end Xad.Digits
