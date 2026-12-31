import Std

/-! Natural-number accounting and the lift from a bounded scalar equality.
The constants match the default paid-checkpoint network at a6530d7.
No runtime floating point, native decision procedure or external library is used. -/
namespace Xad

def capacity : Nat := 184467440737
def period : Nat := 345600
def maxProver : Nat := 8 * (7 * period)
def reserve : Nat := period * 6000 + maxProver
def retainedLimit : Nat := capacity - reserve
def subsidy (height : Nat) : Nat :=
  if height = 0 then 0 else if height ≤ 2 * period then 264000 else 6000

theorem network_capacity : 8 * capacity = 1475739525896 := by decide
theorem paid_reserve : reserve = 2092953600 := by decide
theorem first_period_fits : period * 264000 + (capacity - 2 * period * 264000)
    ≤ retainedLimit := by decide
theorem retained_positive : 0 < retainedLimit := by decide

/-- Count atoms with multiplicity. Distinct slots may have the same amount. -/
def total {α : Type} (f : α → Nat) : List α → Nat
  | [] => 0
  | x :: xs => f x + total f xs

@[simp] theorem total_nil {α} (f : α → Nat) : total f [] = 0 := rfl
@[simp] theorem total_cons {α} (f : α → Nat) (x : α) (xs) :
    total f (x :: xs) = f x + total f xs := rfl

@[simp] theorem total_append {α} (f : α → Nat) (xs ys) :
    total f (xs ++ ys) = total f xs + total f ys := by
  induction xs with
  | nil => simp
  | cons x xs ih => simp [ih, Nat.add_assoc]

theorem total_map {α β} (f : β → Nat) (g : α → β) (xs) :
    total f (xs.map g) = total (fun x => f (g x)) xs := by
  induction xs <;> simp_all

theorem total_bound {α} (f : α → Nat) (xs) (k : Nat)
    (h : ∀ x ∈ xs, f x ≤ k) : total f xs ≤ xs.length * k := by
  induction xs with
  | nil => simp
  | cons x xs ih =>
    have hx := h x (by simp)
    have ht := ih (fun y hy => h y (by simp [hy]))
    simp only [total_cons, List.length_cons, Nat.succ_mul]
    omega

/-- A natural equality modulo a larger number has no hidden carry. -/
theorem lift_eq {x y m : Nat} (hx : x < m) (hy : y < m)
    (h : x % m = y % m) : x = y := by
  rwa [Nat.mod_eq_of_lt hx, Nat.mod_eq_of_lt hy] at h

/-- Even the aggregate of a 64-member ferry plus its fee is small.
The surplus factor of two also accommodates a relaxed two-pool statement. -/
theorem safe_field_limits :
    128 * capacity < 2^254 ∧ 2 * capacity * capacity + capacity < 2^78 ∧
    2^78 < (2:Nat)^254 := by decide

theorem lift_transfer {x y m : Nat} (hm : 2^254 ≤ m)
    (hx : x ≤ 128 * capacity) (hy : y ≤ 128 * capacity)
    (h : x % m = y % m) : x = y := by
  have := safe_field_limits.1
  apply lift_eq (m := m) _ _ h <;> omega

/-- Exact conversion follows from the congruence and the checked remainder.
No premise here says that two different residues stand for different amounts. -/
theorem conversion_quotient {old paid k d r m : Nat}
    (hm : 2^254 ≤ m) (ho : old ≤ capacity) (hp : paid ≤ 2 * capacity)
    (hk : k ≤ capacity) (hd : d ≤ capacity) (hr : r < d)
    (he : (old * k) % m = (paid * d + r) % m) :
    old * k / d = paid := by
  have hl := Nat.mul_le_mul ho hk
  have hu := Nat.mul_le_mul hp hd
  have hc : capacity * capacity ≤ 2 * capacity * capacity := by decide
  have hb := safe_field_limits.2
  have eq := lift_eq (m := m) (x := old * k) (y := paid * d + r) (by omega) (by omega) he
  apply Nat.div_eq_of_lt_le
  · omega
  · rw [Nat.succ_mul]
    omega

/-- A digit is recorded by its inclusive maximum, position weight and value. -/
structure Digit where
  top : Nat
  weight : Nat
  digit : Nat

def Digit.term (d : Digit) := d.weight * d.digit
def Digit.span (d : Digit) := d.weight * d.top

theorem digit_bound (ds : List Digit) (top : Nat)
    (h : ∀ d ∈ ds, d.digit ≤ d.top) (layout : total Digit.span ds = top) :
    total Digit.term ds ≤ top := by
  subst top
  induction ds with
  | nil => simp
  | cons d ds ih =>
    exact Nat.add_le_add (Nat.mul_le_mul_left d.weight (h d (by simp)))
      (ih (fun t ht => h t (by simp [ht])))

theorem ordinary_credit_range (ds : List Digit)
    (h : ∀ d ∈ ds, d.digit ≤ d.top) (layout : total Digit.span ds = capacity - 1) :
    1 ≤ total Digit.term ds + 1 ∧ total Digit.term ds + 1 ≤ capacity := by
  have := digit_bound ds _ h layout
  have : 0 < capacity := by decide
  omega

/-- Rounding each live credit down separately never mints a residual atom. -/
theorem floor_total {α} (f : α → Nat) (xs : List α) (k d : Nat) :
    total (fun x => f x * k / d) xs * d ≤ total f xs * k := by
  induction xs with
  | nil => simp
  | cons x xs ih =>
    simp only [total_cons, Nat.add_mul]
    exact Nat.add_le_add (Nat.div_mul_le_self _ _) ih

def cutAmount (gross amount : Nat) : Nat :=
  if gross ≤ retainedLimit then amount else amount * retainedLimit / gross

theorem cut_total {α} (f : α → Nat) (xs : List α) {gross : Nat}
    (backed : total f xs ≤ gross) :
    total (fun x => cutAmount gross (f x)) xs ≤ min gross retainedLimit := by
  by_cases h : gross ≤ retainedLimit
  · simpa [cutAmount, h, Nat.min_eq_left h] using backed
  · have hd : 0 < gross := by omega
    have mul := floor_total f xs retainedLimit gross
    have step := Nat.le_trans mul (Nat.mul_le_mul_right retainedLimit backed)
    rw [Nat.mul_comm _ gross] at step
    have bound := Nat.le_of_mul_le_mul_left step hd
    simpa [cutAmount, h, Nat.min_eq_right (Nat.le_of_not_le h)] using bound

end Xad
