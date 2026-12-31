import Xad.Rows
import Xad.History

/-! Interpretation of decoded scalar rows as ledger records.
The interpretation parameter fixes the public basis, the natural-number
embedding and canonical serial formatting. It is constant along a path. -/
namespace Xad
open Scalar Scalar.Laws
variable {F : Type} [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] [Laws F]
variable {q : Nat}

structure Encoding (F : Type) [Add F] [Mul F] [Sub F] [OfNat F 0] [OfNat F 1] (q : Nat) where
  direction : Coordinates F
  nonzero : direction.x ≠ 0
  ofNat : Nat → F
  zero : ofNat 0 = 0
  unit : ofNat 1 = 1
  plus : ∀ a b, ofNat (a + b) = ofNat a + ofNat b
  times : ∀ a b, ofNat (a * b) = ofNat a * ofNat b
  modulus : ∀ {a b}, ofNat a = ofNat b → a % q = b % q
  marker : F → Nat

/-- The two range-check shapes after the digit rows have been interpreted. -/
def DigitWitness (amount top : Nat) :=
  ∃ ds, (∀ d ∈ ds, d.digit ≤ d.top) ∧ total Digit.span ds = top ∧ amount = total Digit.term ds

def CreditRange (c : Coin) :=
  (∃ offset, c.atoms = offset + 1 ∧ DigitWitness offset (capacity - 1)) ∨
    DigitWitness c.atoms capacity

theorem digit_witness_le {amount top} (w : DigitWitness amount top) : amount ≤ top := by
  obtain ⟨ds, digits, layout, rfl⟩ := w
  exact digit_bound ds top digits layout

theorem credit_cap {c} (w : CreditRange c) : c.atoms ≤ capacity := by
  rcases w with ⟨n, eq, hw⟩ | hw
  · have := digit_witness_le hw
    have : 0 < capacity := by decide
    omega
  · exact digit_witness_le hw

/-- Each target is a sum of the actual output coordinates and its public fee. -/
def feePoint (m : Encoding F q) (fee : Nat) : Coordinates F := ⟨0, m.ofNat fee⟩

end Xad
