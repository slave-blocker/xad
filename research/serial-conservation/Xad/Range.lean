import Xad.DigitRows

/-! Composition of the normalized digit rows in the two binding coordinates.
The ghost integer of a credit is read from its exact projection. -/
namespace Xad.Digits
open Scalar Scalar.Laws
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat} {m : Encoding F q}

def signals (m : Encoding F q) : List (Entry F) → F
  | [] => 0
  | e :: es => m.ofNat e.weight * e.signal m + signals m es

theorem weight_row {t half : F} {e : Entry F} {d : Nat}
    (eq : e.signal m = t * (m.ofNat d - half * m.ofNat e.top)) :
    m.ofNat e.weight * e.signal m =
      t * (m.ofNat (e.weight * d) - half * m.ofNat e.span) := by
  rw [eq, mul_front _ t, mul_sub (m.ofNat e.weight), mul_front _ half,
    ← m.times, ← m.times]
  rfl

theorem collect_digits {rows : List (Entry F)} {half t : F}
    (checks : ∀ e ∈ rows, RowOK m half t e) :
    ∃ ds : List Digit, (∀ d ∈ ds, d.digit ≤ d.top) ∧
      total Digit.span ds = total Entry.span rows ∧
      signals m rows = t * (m.ofNat (total Digit.term ds) - half * m.ofNat (total Entry.span rows)) := by
  induction rows with
  | nil =>
    exact ⟨[], by simp, rfl, by simp only [signals, total_nil, m.zero, mul_zero, sub_zero]⟩
  | cons e es ih =>
    obtain ⟨d,hd,eq⟩ := extract_digit (checks e (by simp))
    obtain ⟨ds, digits, layout, sig⟩ := ih (fun row mem => checks row (by simp [mem]))
    refine ⟨⟨e.top,e.weight,d⟩::ds, ?_, ?_, ?_⟩
    · intro a ha
      rcases List.mem_cons.mp ha with rfl | old
      · exact hd
      · exact digits _ old
    · rw [total_cons, total_cons, layout]
      rfl
    · rw [signals, weight_row eq, sig, total_cons, total_cons, m.plus, m.plus, mul_add half,
        sum_diff, mul_add t]
      rfl

/-- After correction by the checked setup offsets, the same residual
mask appears in both equations. All coefficient equalities are exact. -/
def Equations (m : Encoding F q) (x : Coordinates F) (top : Nat) :=
  ∃ (rows : List (Entry F)) (t half mask : F),
    t ≠ 0 ∧ half + half = 1 ∧
    (∀ e ∈ rows, RowOK m half t e) ∧ total Entry.span rows = top ∧
    t * x.x = m.direction.x * mask ∧
    t * x.y = m.direction.y * mask + (t * (half * m.ofNat top) + signals m rows)

theorem normalized_value {x : Coordinates F} {top : Nat}
    (valid : Equations m x top) :
    ∃ n, DigitWitness n top ∧ Represents m.direction x (m.ofNat n) := by
  obtain ⟨rows,t,half,pad,nz,_,proof,layout,first,second⟩ := valid
  obtain ⟨ds,digits,span,sig⟩ := collect_digits proof
  let n := total Digit.term ds
  refine ⟨n, ⟨ds,digits,span.trans layout,rfl⟩, ?_⟩
  rw [layout] at sig
  rw [sig, ← mul_add, add_comm (half * m.ofNat top), sub_add] at second
  have residual : t * (x.y - m.ofNat n) = m.direction.y * pad := by
    rw [mul_sub, second, add_sub]
  have zero := project_residual nz first residual
  unfold projection at zero
  rw [mul_sub, sub_swap] at zero
  exact eq_of_diff_zero zero

/-- Naming convention for ghost amounts. A ranged coordinate's name
agrees with its canonical residue, if such a residue is exhibited. -/
structure Ranged (m : Encoding F q) (x : Coordinates F) (amount top : Nat) : Prop where
  equations : Equations m x top
  name : ∀ n ≤ top, Represents m.direction x (m.ofNat n) → amount = n

theorem canonical_name {x : Coordinates F} {a top : Nat} (valid : Equations m x top)
    (bound : top < q) (canonical : a < q) (rep : Represents m.direction x (m.ofNat a)) :
    Ranged m x a top := by
  refine ⟨valid, ?_⟩
  intro n hn value
  exact lift_eq canonical (Nat.lt_of_le_of_lt hn bound)
    (m.modulus (cancel m.nonzero (rep.symm.trans value)))

theorem ranged_value {x : Coordinates F} {a top : Nat} (proof : Ranged m x a top) :
    DigitWitness a top ∧ Represents m.direction x (m.ofNat a) := by
  obtain ⟨n,digits,rep⟩ := normalized_value proof.equations
  rw [proof.name n (digit_witness_le digits) rep]
  exact ⟨digits,rep⟩

/-- Ordinary credits check the offset from one. A swap can settle to zero. -/
def CertifiedCredit (m : Encoding F q) (x : Coordinates F) (c : Coin) :=
  (∃ n y, c.atoms = n + 1 ∧ x = y.plus (feePoint m 1) ∧ Ranged m y n (capacity - 1)) ∨
    Ranged m x c.atoms capacity

theorem certified_value {x : Coordinates F} {c : Coin} (ok : CertifiedCredit m x c) :
    CreditRange c ∧ Represents m.direction x (m.ofNat c.atoms) := by
  rcases ok with ⟨n,y,eq,rfl,hw⟩ | hw
  · obtain ⟨digits,rep⟩ := ranged_value hw
    refine ⟨.inl ⟨n,eq,digits⟩,?_⟩
    rw [eq, m.plus]
    apply rep_sum rep
    simp only [feePoint, Represents, Coordinates.proj, projection, mul_zero, sub_zero]
  · have h := ranged_value hw
    exact ⟨.inr h.1,h.2⟩

end Xad.Digits
