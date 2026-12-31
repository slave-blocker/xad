import Std

/-! Standard scalar identities, stated as parameters so the selector
argument works in any commutative integral domain. No field secrets or
computational assumptions occur in these statements. -/
namespace Xad.Scalar

class Laws (F : Type) [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] : Prop where
  nontrivial : (1 : F) ≠ 0
  add_zero (x : F) : x + 0 = x
  add_comm (x y : F) : x + y = y + x
  add_assoc (x y z : F) : x + y + z = x + (y + z)
  sub_add (x y : F) : x - y + y = x
  add_sub (x y : F) : x + y - y = x
  mul_zero (x : F) : x * 0 = 0
  mul_one (x : F) : x * 1 = x
  mul_comm (x y : F) : x * y = y * x
  mul_assoc (x y z : F) : x * y * z = x * (y * z)
  mul_add (x y z : F) : x * (y + z) = x * y + x * z
  cancel {x y z : F} : x ≠ 0 → x * y = x * z → y = z

/-- An independent instance witnesses consistency of the algebraic
hypotheses. The proofs below quantify over the scalar type. -/
instance : Laws Int where
  nontrivial := by decide
  add_zero := Int.add_zero
  add_comm := Int.add_comm
  add_assoc := Int.add_assoc
  sub_add := Int.sub_add_cancel
  add_sub := Int.add_sub_cancel
  mul_zero := Int.mul_zero
  mul_one := Int.mul_one
  mul_comm := Int.mul_comm
  mul_assoc := Int.mul_assoc
  mul_add := Int.mul_add
  cancel := Int.eq_of_mul_eq_mul_left

open Laws
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]

theorem zero_add (x : F) : 0 + x = x := by rw [add_comm, add_zero]
theorem zero_mul (x : F) : 0 * x = 0 := by rw [mul_comm, mul_zero]
theorem one_mul (x : F) : 1 * x = x := by rw [mul_comm, mul_one]
theorem sub_zero (x : F) : x - 0 = x := by
  simpa only [add_zero] using sub_add x 0

theorem eq_sub_of_add {x y z : F} (h : x + z = y) : x = y - z := by
  rw [← h, add_sub]

theorem add_cancel {x y z : F} (h : x + z = y + z) : x = y := by
  rw [eq_sub_of_add h, add_sub]

theorem sub_ne {x y : F} (ne : x ≠ y) : x - y ≠ 0 := by
  intro eq
  have h := sub_add x y
  rw [eq, zero_add] at h
  exact ne h.symm

theorem sub_self (x : F) : x - x = 0 := (eq_sub_of_add (zero_add x)).symm

theorem sub_sum (x y z : F) : x - y - z = x - (y + z) := by
  apply eq_sub_of_add
  rw [add_comm y z, ← add_assoc, sub_add, sub_add]

theorem sub_swap (x y z : F) : x - y - z = x - z - y := by
  rw [sub_sum, add_comm y z, sub_sum]

theorem add_pairs (a b c d : F) : a + b + (c + d) = a + c + (b + d) := by
  rw [add_assoc, ← add_assoc b c d, add_comm b c, add_assoc c b d, ← add_assoc]

theorem sum_diff (a b c d : F) : (a + b) - (c + d) = (a - c) + (b - d) := by
  symm
  apply eq_sub_of_add
  rw [add_pairs, sub_add, sub_add]

theorem diff_diff (a b c d : F) : (a - b) - (c - d) = (a - c) - (b - d) := by
  apply add_cancel (z := c - d)
  rw [sub_add]
  apply add_cancel (z := b - d)
  rw [add_assoc, add_comm (c - d), ← add_assoc, sub_add]
  apply add_cancel (z := d)
  rw [add_assoc, sub_add, sub_add, add_assoc, sub_add, sub_add]

theorem common_pad (x y z : F) : (z + x) - (z + y) = x - y := by
  rw [sum_diff, sub_self, zero_add]

theorem mul_sub (a b c : F) : a * (b - c) = a * b - a * c := by
  apply eq_sub_of_add
  rw [← mul_add, sub_add]

theorem sub_mul (a b c : F) : (a - b) * c = a * c - b * c := by
  rw [mul_comm, mul_sub, mul_comm c, mul_comm c]

theorem mul_front (a b c : F) : a * (b * c) = b * (a * c) := by
  rw [← mul_assoc, mul_comm a b, mul_assoc]

theorem mul_eq_zero {a b : F} (ab : a * b = 0) : a = 0 ∨ b = 0 := by
  by_cases ha : a = 0
  · exact .inl ha
  · exact .inr (cancel ha (ab.trans (mul_zero a).symm))

theorem unique_inverse {key s t : F} (hs : key * s = 1) (ht : key * t = 1) :
    key ≠ 0 ∧ s = t := by
  have nonzero : key ≠ 0 := by
    intro hz
    rw [hz, zero_mul] at hs
    exact nontrivial hs.symm
  exact ⟨nonzero, cancel nonzero (hs.trans ht.symm)⟩

/-- Division-free projection of a normalized binding, scaled by b0. -/
def projection (b0 b1 x y : F) := b0 * y - b1 * x

theorem project_binding (b0 b1 mask amount : F) :
    projection b0 b1 (b0 * mask) (amount + b1 * mask) = b0 * amount := by
  unfold projection
  rw [mul_add, mul_front b0 b1, add_sub]

theorem project_residual {b0 b1 x y r pad : F} (hr : r ≠ 0)
    (hx : r * x = b0 * pad) (hy : r * y = b1 * pad) :
    projection b0 b1 x y = 0 := by
  apply cancel hr
  unfold projection
  rw [mul_zero, mul_sub, mul_front r b0, mul_front r b1, hx, hy, mul_front b0 b1,
    sub_self]

theorem amount_unique {b0 b1 x y m n v w : F} (hb : b0 ≠ 0)
    (a : x = b0 * m) (b : y = v + b1 * m)
    (c : x = b0 * n) (d : y = w + b1 * n) : v = w := by
  have eq := cancel hb (a.symm.trans c)
  rw [eq] at b
  exact add_cancel (b.symm.trans d)

end Xad.Scalar
